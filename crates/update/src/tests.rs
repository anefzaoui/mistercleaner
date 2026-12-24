//! End to end, against a fake GitHub on this computer's loopback (127.0.0.1) only: its API's
//! latest-release answer, its pages' redirects, the repository's CHANGELOG.md at the tag, and a
//! release whose `SHA256SUMS.txt` is signed by a throwaway key made in the test. The check finds
//! the release, and the file is fetched and checked as "Update now" will; a changed file, a
//! changed list, another key's signature or none at all are refused, and a rate-limited API gives
//! way to the pages. No test reaches any other server.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use crate::fetch::fetch_with;
use crate::openpgp::test_key::TestKey;
use crate::release::{SUMS, SUMS_SIG};
use crate::{Arch, Error, Found, Install, Net, Progress, REPO, Sources, check};

pub(crate) const VERSION: &str = "9.9.9";
pub(crate) const TAG: &str = "v9.9.9";

/// One answer of the fake server.
#[derive(Clone)]
pub(crate) struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    /// Only so much of the body is sent, then this happens.
    cut: Option<(usize, Cut)>,
    /// Answers `Range: bytes=N-` with the rest from byte N, as GitHub does.
    ranges: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum Cut {
    /// The connection is closed.
    Close,
    /// Nothing more comes until the other side closes it.
    Hold,
}

impl Reply {
    pub(crate) fn ok(body: impl Into<Vec<u8>>) -> Reply {
        Reply {
            status: 200,
            headers: Vec::new(),
            body: body.into(),
            cut: None,
            ranges: true,
        }
    }

    /// The first `sent` bytes only, then `how`.
    pub(crate) fn cut(mut self, sent: usize, how: Cut) -> Reply {
        self.cut = Some((sent, how));
        self
    }

    /// The whole file whatever part is asked for.
    pub(crate) fn without_ranges(mut self) -> Reply {
        self.ranges = false;
        self
    }

    /// What is sent when the request asks for the bytes from `at` on.
    fn from_byte(mut self, at: Option<usize>) -> Reply {
        let Some(at) = at.filter(|_| self.ranges && self.status == 200) else {
            return self;
        };
        let whole = self.body.len();
        if at >= whole {
            return Reply::status(416);
        }
        self.status = 206;
        let range = format!("bytes {at}-{}/{whole}", whole - 1);
        self.headers.push(("Content-Range".into(), range));
        self.body.drain(..at);
        self
    }

    fn redirect(to: &str) -> Reply {
        Reply {
            headers: vec![("Location".into(), to.into())],
            ..Reply::status(302)
        }
    }

    /// GitHub's API refusing for its rate limit.
    fn rate_limited() -> Reply {
        Reply {
            headers: vec![("x-ratelimit-remaining".into(), "0".into())],
            body: br#"{"message":"API rate limit exceeded for 127.0.0.1."}"#.to_vec(),
            ..Reply::status(403)
        }
    }

    pub(crate) fn status(status: u16) -> Reply {
        Reply {
            status,
            headers: Vec::new(),
            body: Vec::new(),
            cut: None,
            ranges: false,
        }
    }
}

type Routes = Arc<Mutex<HashMap<String, Reply>>>;

/// A server on 127.0.0.1 answering its routes (path → reply; 404 for any other), one request
/// per connection, keeping each request's method and path. It lives as long as the test's
/// process.
pub(crate) struct Server {
    pub(crate) base: String,
    routes: Routes,
    log: Arc<Mutex<Vec<(String, String)>>>,
    /// The first byte of each part asked for.
    parts: Arc<Mutex<Vec<usize>>>,
}

impl Server {
    pub(crate) fn start() -> Server {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let routes: Routes = Arc::default();
        let log = Arc::new(Mutex::new(Vec::new()));
        let parts: Arc<Mutex<Vec<usize>>> = Arc::default();
        let (answers, seen, asked) = (routes.clone(), log.clone(), parts.clone());
        std::thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                let mut reader = BufReader::new(&conn);
                let mut first = String::new();
                if reader.read_line(&mut first).is_err() {
                    continue;
                }
                // The rest of the request's head, up to its blank line.
                let mut from = None;
                loop {
                    let mut line = String::new();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) if line.trim().is_empty() => break,
                        Ok(_) => {
                            let line = line.trim().to_ascii_lowercase();
                            let range = line.strip_prefix("range: bytes=");
                            from = from.or(range.and_then(|r| r.strip_suffix('-')?.parse().ok()));
                        }
                    }
                }
                let mut words = first.split(' ');
                let method = words.next().unwrap_or("").to_owned();
                let path = words.next().unwrap_or("/").to_owned();
                seen.lock().unwrap().push((method.clone(), path.clone()));
                let reply = answers.lock().unwrap().get(&path).cloned();
                let reply = reply.unwrap_or_else(|| Reply::status(404));
                // Asked again where a redirect leads: only that counts.
                if reply.status != 302 {
                    asked.lock().unwrap().extend(from);
                }
                let reply = reply.from_byte(from);
                let mut head = format!(
                    "HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                    reply.status,
                    reply.body.len()
                );
                for (k, v) in &reply.headers {
                    head.push_str(&format!("{k}: {v}\r\n"));
                }
                head.push_str("\r\n");
                let mut out = &conn;
                let _ = out.write_all(head.as_bytes());
                if method != "HEAD" {
                    let sent = reply.cut.map_or(reply.body.len(), |(sent, _)| sent);
                    let _ = out.write_all(&reply.body[..sent]);
                }
                let _ = out.flush();
                if let Some((_, Cut::Hold)) = reply.cut {
                    let _ = std::io::copy(&mut reader, &mut std::io::sink());
                }
            }
        });
        Server {
            base,
            routes,
            log,
            parts,
        }
    }

    pub(crate) fn route(&self, path: &str, reply: Reply) {
        self.routes.lock().unwrap().insert(path.to_owned(), reply);
    }

    /// The requests so far: (method, path).
    pub(crate) fn log(&self) -> Vec<(String, String)> {
        self.log.lock().unwrap().clone()
    }

    /// The first byte of each part asked for so far.
    pub(crate) fn parts(&self) -> Vec<usize> {
        self.parts.lock().unwrap().clone()
    }

    /// The paths asked for so far.
    pub(crate) fn paths(&self) -> Vec<String> {
        self.log().into_iter().map(|(_, p)| p).collect()
    }

    /// The fake GitHub's addresses, the way the check reads them.
    fn sources(&self) -> Sources {
        Sources {
            feed: format!("{}{}", self.base, api_path()),
            web: format!("{}/web", self.base),
            raw: format!("{}/raw", self.base),
        }
    }
}

fn api_path() -> String {
    format!("/api/repos/{REPO}/releases/latest")
}

/// Release file `name`'s address on the fake GitHub's pages.
fn download_path(name: &str) -> String {
    format!("/web/{REPO}/releases/download/{TAG}/{name}")
}

/// Where the fake GitHub keeps file `name` (its download address redirects there).
pub(crate) fn object_path(name: &str) -> String {
    format!("/objects/{name}")
}

/// The release file a plain zip copy on this processor updates from.
pub(crate) fn zip_name() -> String {
    Install::PlainZip.assets(VERSION).remove(0)
}

/// The file itself: 300 kB, so it arrives in many pieces.
pub(crate) fn zip_bytes() -> Vec<u8> {
    (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect()
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, data);
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// A release's checksum list for `files`, as the release workflow writes it.
pub(crate) fn sums_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    files
        .iter()
        .map(|(name, data)| format!("{}  {name}\n", sha256_hex(data)))
        .collect::<String>()
        .into_bytes()
}

/// A release of [`VERSION`] on the fake GitHub, its list signed by `key`.
pub(crate) struct Fake {
    /// Published files: name → what the server sends for it (`None`: listed, never served).
    files: Vec<(String, Option<Vec<u8>>)>,
    /// The API refuses for its rate limit.
    rate_limited: bool,
    /// The pages give the release.
    pages: bool,
}

impl Fake {
    pub(crate) fn new(key: &TestKey) -> Fake {
        let zip = zip_bytes();
        let other = b"the x86 setup".to_vec();
        let x86 = Install::Installer
            .assets_of(Some(Arch::X86), VERSION)
            .remove(0);
        let sums = sums_of(&[(&zip_name(), &zip), (&x86, &other)]);
        let sig = key.sign(&sums);
        Fake {
            files: vec![
                (SUMS.into(), Some(sums)),
                (SUMS_SIG.into(), Some(sig)),
                (zip_name(), Some(zip)),
                (x86, Some(other)),
            ],
            rate_limited: false,
            pages: true,
        }
    }

    pub(crate) fn set(&mut self, name: &str, body: Option<Vec<u8>>) {
        self.files.iter_mut().find(|(n, _)| n == name).unwrap().1 = body;
    }

    pub(crate) fn publish(&mut self, name: &str, body: &[u8]) {
        self.files.retain(|(n, _)| n != name);
        self.files.push((name.to_owned(), Some(body.to_vec())));
    }

    pub(crate) fn remove(&mut self, name: &str) {
        self.files.retain(|(n, _)| n != name);
    }

    /// Serve it: the API's answer listing every file at its download address, which redirects
    /// to where the file is kept, as GitHub's does; the pages' `releases/latest` redirecting to
    /// the tag's page; CHANGELOG.md at the tag.
    pub(crate) fn serve(&self) -> Server {
        let server = Server::start();
        for (name, body) in &self.files {
            server.route(&download_path(name), Reply::redirect(&object_path(name)));
            if let Some(body) = body {
                server.route(&object_path(name), Reply::ok(body.clone()));
            }
        }
        if self.pages {
            server.route(
                &format!("/web/{REPO}/releases/latest"),
                Reply::redirect(&format!("/web/{REPO}/releases/tag/{TAG}")),
            );
            server.route(
                &format!("/web/{REPO}/releases/tag/{TAG}"),
                Reply::ok("<html>the release's page, never asked for</html>"),
            );
            server.route(
                &format!("/raw/{REPO}/{TAG}/CHANGELOG.md"),
                Reply::ok(format!(
                    "# Changelog\n\n## [{VERSION}] - 2027-03-04\n\n### Added\n\n- Things.\n\n## [0.1.0] - 2026-12-30\n"
                )),
            );
        }
        let api = if self.rate_limited {
            Reply::rate_limited()
        } else {
            let assets: Vec<String> = self
                .files
                .iter()
                .map(|(n, _)| {
                    format!(
                        r#"{{"name":"{n}","browser_download_url":"{}{}"}}"#,
                        server.base,
                        download_path(n)
                    )
                })
                .collect();
            Reply::ok(format!(
                r#"{{"tag_name":"{TAG}","published_at":"2027-03-04T05:06:07Z","body":"Notes from the API","html_url":"{}/web/{REPO}/releases/tag/{TAG}","assets":[{}]}}"#,
                server.base,
                assets.join(",")
            ))
        };
        server.route(&api_path(), api);
        server
    }
}

/// As the app makes it: loopback is reached past any system proxy.
pub(crate) fn net() -> Net {
    Net::new().unwrap()
}

/// With `server` as the proxy: it logs what it is asked to pass on, by whole address.
pub(crate) fn net_through(server: &Server) -> Net {
    let proxy = reqwest::Proxy::all(&server.base).unwrap();
    Net::build(Some(proxy), crate::Ask::Any).unwrap()
}

/// The check, as a plain zip copy of 0.1.0 makes it; the release it found.
pub(crate) async fn found(server: &Server) -> crate::Release {
    match check(&net(), &server.sources(), "0.1.0", Install::PlainZip)
        .await
        .unwrap()
    {
        Found::Newer(release) => release,
        Found::Latest => panic!("no newer release found"),
    }
}

/// The names of what is in `dir`.
pub(crate) fn left(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The happy path: the API names the release, its list is signed by the key, the file
/// arrives in pieces into `<name>.download` and is renamed once its SHA-256 matches.
#[tokio::test]
async fn an_update_is_found_downloaded_and_checked_against_the_signed_list() {
    let key = TestKey::ed25519();
    let server = Fake::new(&key).serve();
    let release = found(&server).await;
    assert_eq!(release.version, VERSION);
    assert_eq!(release.date, "2027-03-04");
    assert_eq!(release.notes, "Notes from the API");
    assert_eq!(release.assets.len(), 4);
    let name = release.update_file(Install::PlainZip).unwrap().to_owned();
    assert_eq!(name, zip_name());

    let dir = tempfile::tempdir().unwrap();
    let updates = dir.path().join("updates");
    let progress = Progress::default();
    let public = key.public_armored();
    let signed = |sums: &[u8], sig: &[u8]| crate::signed_by(&public, sums, sig);
    let file = fetch_with(&net(), &release.assets, &name, &updates, &progress, &signed)
        .await
        .unwrap();
    assert_eq!(file.path(), updates.join(&name));
    assert_eq!(std::fs::read(file.path()).unwrap(), zip_bytes());
    assert_eq!(left(&updates), [name.as_str()], "no .download left");
    assert_eq!(progress.got.load(Ordering::Relaxed), 300_000);
    assert_eq!(progress.fraction(), Some(1.0));
    // The list, its signature and the file, each through its redirect.
    let paths = server.paths();
    for n in [SUMS, SUMS_SIG, name.as_str()] {
        assert!(paths.contains(&object_path(n)), "{n}: {paths:?}");
    }
    // An RSA release key works the same way.
    let rsa = TestKey::rsa();
    let server = Fake::new(&rsa).serve();
    let release = found(&server).await;
    let public = rsa.public_armored();
    let signed = |sums: &[u8], sig: &[u8]| crate::signed_by(&public, sums, sig);
    let rsa_dir = dir.path().join("rsa");
    fetch_with(&net(), &release.assets, &name, &rsa_dir, &progress, &signed)
        .await
        .unwrap();
    assert_eq!(left(&rsa_dir), [name.as_str()]);
}

/// A program without a release key asks for nothing, not even the list, and leaves nothing on the
/// disk, whatever the release says of itself: neither the fetch nor the whole job does. Once a key
/// is built in, a release that isn't signed by it is refused instead.
#[tokio::test]
async fn a_build_without_a_key_never_downloads() {
    let key = TestKey::ed25519();
    let server = Fake::new(&key).serve();
    let release = found(&server).await;
    let before = server.log().len();
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let progress = Progress::default();
    let err = crate::fetch(&net(), &release.assets, &zip_name(), &own, &progress).await;
    if crate::has_release_key() {
        assert!(matches!(err, Err(Error::BadSignature)), "{err:?}");
        return;
    }
    assert!(matches!(err, Err(Error::NoKey)), "{err:?}");
    let (woken, wakes) = std::sync::mpsc::channel();
    let job = crate::job::Job::start(
        crate::job::Wanted {
            release,
            install: Install::PlainZip,
            current: "0.1.0".into(),
            updates: own.clone(),
            program_dir: dir.path().to_owned(),
        },
        move || woken.send(()).unwrap(),
    );
    wakes.recv().unwrap();
    let done = job.poll();
    assert!(matches!(done, Some(Err(Error::NoKey))), "{done:?}");
    assert_eq!(server.log().len(), before, "a request was made");
    assert!(left(dir.path()).is_empty());
}

/// The fake's list, as served.
fn sums_of_fake(fake: &Fake) -> Vec<u8> {
    fake.files
        .iter()
        .find(|(n, _)| n == SUMS)
        .and_then(|(_, b)| b.clone())
        .unwrap()
}

/// A file that isn't the one the signed list names is deleted, under either name.
#[tokio::test]
async fn a_changed_file_is_deleted() {
    let key = TestKey::ed25519();
    let mut fake = Fake::new(&key);
    let mut changed = zip_bytes();
    changed[123_456] ^= 1;
    fake.set(&zip_name(), Some(changed));
    let server = fake.serve();
    let release = found(&server).await;
    let dir = tempfile::tempdir().unwrap();
    let public = key.public_armored();
    let signed = |sums: &[u8], sig: &[u8]| crate::signed_by(&public, sums, sig);
    let progress = Progress::default();
    let err = fetch_with(
        &net(),
        &release.assets,
        &zip_name(),
        dir.path(),
        &progress,
        &signed,
    )
    .await;
    assert!(matches!(err, Err(Error::BadChecksum)), "{err:?}");
    assert!(left(dir.path()).is_empty(), "{:?}", left(dir.path()));
    // It was downloaded whole before it was refused.
    assert_eq!(progress.got.load(Ordering::Relaxed), 300_000);
    // A file the list doesn't name at all isn't downloaded.
    let err = fetch_with(
        &net(),
        &release.assets,
        "MisterCleaner-9.9.9-unknown.zip",
        dir.path(),
        &progress,
        &signed,
    )
    .await;
    assert!(
        matches!(&err, Err(Error::Missing(m)) if m.starts_with("checksum")),
        "{err:?}"
    );
}

/// A list changed after it was signed, or signed by another key, is refused before any file is
/// asked for.
#[tokio::test]
async fn a_changed_list_or_another_keys_is_refused_before_any_download() {
    let key = TestKey::ed25519();
    let public = key.public_armored();
    let signed = |sums: &[u8], sig: &[u8]| crate::signed_by(&public, sums, sig);
    let dir = tempfile::tempdir().unwrap();

    let mut changed = Fake::new(&key);
    let mut sums = sums_of_fake(&changed);
    // The x86 setup's line names the zip's checksum instead.
    let text = String::from_utf8(sums.clone()).unwrap();
    let zip_hash = text.lines().next().unwrap().split(' ').next().unwrap();
    let swapped: String = text
        .lines()
        .map(|l| {
            if l.ends_with(".exe") {
                format!("{zip_hash}  {}\n", l.split("  ").nth(1).unwrap())
            } else {
                format!("{l}\n")
            }
        })
        .collect();
    assert_ne!(swapped.as_bytes(), &sums[..]);
    sums = swapped.into_bytes();
    changed.set(SUMS, Some(sums));

    let mut other = Fake::new(&key);
    let stranger = TestKey::ed25519();
    other.set(SUMS_SIG, Some(stranger.sign(&sums_of_fake(&other))));

    for fake in [changed, other] {
        let server = fake.serve();
        let release = found(&server).await;
        let err = fetch_with(
            &net(),
            &release.assets,
            &zip_name(),
            dir.path(),
            &Progress::default(),
            &signed,
        )
        .await;
        assert!(matches!(err, Err(Error::BadSignature)), "{err:?}");
        assert!(!server.paths().contains(&object_path(&zip_name())));
        assert!(left(dir.path()).is_empty());
    }
}

/// A release without its list's signature is never installed: "Update now" isn't offered (its
/// page is), and a fetch fails without downloading the file, whether the signature isn't
/// listed or listed but not there.
#[tokio::test]
async fn without_its_signature_nothing_is_installed() {
    let key = TestKey::ed25519();
    let public = key.public_armored();
    let signed = |sums: &[u8], sig: &[u8]| crate::signed_by(&public, sums, sig);
    let dir = tempfile::tempdir().unwrap();

    let mut unlisted = Fake::new(&key);
    unlisted.remove(SUMS_SIG);
    let server = unlisted.serve();
    let release = found(&server).await;
    assert_eq!(release.update_file(Install::PlainZip), None);
    let err = fetch_with(
        &net(),
        &release.assets,
        &zip_name(),
        dir.path(),
        &Progress::default(),
        &signed,
    )
    .await;
    assert!(
        matches!(&err, Err(Error::Missing(m)) if m == SUMS_SIG),
        "{err:?}"
    );

    let mut gone = Fake::new(&key);
    gone.set(SUMS_SIG, None);
    let server = gone.serve();
    let release = found(&server).await;
    assert!(release.update_file(Install::PlainZip).is_some());
    let err = fetch_with(
        &net(),
        &release.assets,
        &zip_name(),
        dir.path(),
        &Progress::default(),
        &signed,
    )
    .await;
    assert!(
        matches!(&err, Err(Error::Http(e)) if e.status() == Some(reqwest::StatusCode::NOT_FOUND)),
        "{err:?}"
    );
    assert!(!server.paths().contains(&object_path(&zip_name())));
    assert!(left(dir.path()).is_empty());
}

/// GitHub's API refuses for its rate limit: the release is found on the pages (the tag
/// `releases/latest` redirects to, never the release's page itself), its notes in CHANGELOG.md
/// at the tag, and the files this copy needs asked for without downloading them; they are then
/// fetched and checked as the API's are.
#[tokio::test]
async fn a_rate_limited_api_gives_way_to_the_release_pages() {
    let key = TestKey::ed25519();
    let mut fake = Fake::new(&key);
    fake.rate_limited = true;
    let server = fake.serve();
    let release = found(&server).await;
    let web = format!("{}/web", server.base);
    assert_eq!(release.version, VERSION);
    assert_eq!(release.date, "2027-03-04");
    assert_eq!(release.notes, "### Added\n\n- Things.");
    assert_eq!(release.page, format!("{web}/{REPO}/releases/tag/{TAG}"));
    let url = |n: &str| format!("{}{}", server.base, download_path(n));
    // Only what this copy needs: the list, its signature, the plain zip (not the x86 setup).
    assert_eq!(
        release.assets,
        [SUMS, SUMS_SIG, zip_name().as_str()]
            .map(|n| (n.to_owned(), url(n)))
            .to_vec()
    );
    assert_eq!(
        server.log(),
        [
            ("GET", api_path()),
            ("GET", format!("/web/{REPO}/releases/latest")),
            ("GET", format!("/raw/{REPO}/{TAG}/CHANGELOG.md")),
            ("HEAD", download_path(SUMS)),
            ("HEAD", download_path(SUMS_SIG)),
            ("HEAD", download_path(&zip_name())),
        ]
        .map(|(m, p)| (m.to_owned(), p))
        .to_vec()
    );
    let dir = tempfile::tempdir().unwrap();
    let public = key.public_armored();
    let signed = |sums: &[u8], sig: &[u8]| crate::signed_by(&public, sums, sig);
    let file = fetch_with(
        &net(),
        &release.assets,
        &zip_name(),
        dir.path(),
        &Progress::default(),
        &signed,
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(file.path()).unwrap(), zip_bytes());
}

/// When the pages don't give the release either, the error is the API's refusal for its rate
/// limit; a redirect off GitHub's pages' server is never followed.
#[tokio::test]
async fn when_the_pages_fail_too_the_rate_limit_is_the_error() {
    let key = TestKey::ed25519();
    let mut fake = Fake::new(&key);
    fake.rate_limited = true;
    fake.pages = false;
    let server = fake.serve();
    let err = check(&net(), &server.sources(), "0.1.0", Install::PlainZip).await;
    assert!(
        matches!(&err, Err(Error::RateLimited(e)) if e.status() == Some(reqwest::StatusCode::FORBIDDEN)),
        "{err:?}"
    );
    // `localhost` is another host than `127.0.0.1`, as far as the address says.
    let elsewhere = server.base.replace("127.0.0.1", "localhost");
    server.route(
        &format!("/web/{REPO}/releases/latest"),
        Reply::redirect(&format!("{elsewhere}/web/{REPO}/releases/tag/{TAG}")),
    );
    let err = check(&net(), &server.sources(), "0.1.0", Install::PlainZip).await;
    assert!(matches!(&err, Err(Error::RateLimited(_))), "{err:?}");
    let err =
        crate::github::latest_tag(net().hops.to(&server.base), &server.sources().web, REPO).await;
    assert!(
        matches!(&err, Err(Error::BadRelease(m)) if m.contains("leads to")),
        "{err:?}"
    );
}

/// No release yet (404) or none newer: the latest version. Any other refusal is an error,
/// without the pages.
#[tokio::test]
async fn no_newer_release_is_the_latest_version() {
    let key = TestKey::ed25519();
    let server = Fake::new(&key).serve();
    for current in [VERSION, "10.0.0", "v9.9.9"] {
        let found = check(&net(), &server.sources(), current, Install::PlainZip).await;
        assert!(matches!(found, Ok(Found::Latest)), "{current}: {found:?}");
    }
    server.route(&api_path(), Reply::status(404));
    let found = check(&net(), &server.sources(), "0.1.0", Install::PlainZip).await;
    assert!(matches!(found, Ok(Found::Latest)), "{found:?}");
    server.route(&api_path(), Reply::status(500));
    let err = check(&net(), &server.sources(), "0.1.0", Install::PlainZip).await;
    assert!(matches!(&err, Err(Error::Http(_))), "{err:?}");
    assert!(!server.paths().iter().any(|p| p.starts_with("/web/")));
    // A list larger than any can be is refused as it arrives.
    server.route(
        &object_path(SUMS),
        Reply::ok(vec![b'a'; crate::fetch::MAX_TEXT + 1]),
    );
    let assets = [SUMS, SUMS_SIG, zip_name().as_str()]
        .map(|n| (n.to_owned(), format!("{}{}", server.base, download_path(n))));
    let err = fetch_with(
        &net(),
        &assets,
        &zip_name(),
        tempfile::tempdir().unwrap().path(),
        &Progress::default(),
        &|_, _| true,
    )
    .await;
    assert!(matches!(&err, Err(Error::TooLarge(_))), "{err:?}");
    // The file's name must be a name, nothing that climbs out of the folder.
    let err = fetch_with(
        &net(),
        &assets,
        "../x.zip",
        tempfile::tempdir().unwrap().path(),
        &Progress::default(),
        &|_, _| true,
    )
    .await;
    assert!(matches!(&err, Err(Error::BadRelease(_))), "{err:?}");
}

/// The release key built in: the placeholder accepts nothing; once the maintainer's key is
/// there, it must be one this reads, with a key that signs now (an expired or unreadable key
/// would leave every installed copy unable to update).
#[test]
fn the_release_key_is_the_placeholder_or_a_key_that_signs() {
    let key = TestKey::ed25519();
    let sums = b"list\n";
    let sig = key.sign(sums);
    if crate::has_release_key() {
        let raw = crate::openpgp::unarmor(crate::RELEASE_KEY.as_bytes(), "PUBLIC KEY BLOCK")
            .expect("the release key is an armored public key block");
        let keys = crate::openpgp::public_keys(&raw).expect("a key this reads");
        assert!(
            keys.iter()
                .any(|k| k.signs_at(crate::openpgp::test_key::now()))
        );
    } else {
        assert!(!crate::signed_by_mcl(sums, &sig));
        assert!(!crate::signed_by_mcl(b"", b""));
    }
    assert!(!crate::signed_by_mcl(sums, &sig));
}

/// A person's proxy gets every request but those to this computer, which never leave it.
#[tokio::test]
async fn only_loopback_goes_past_the_proxy() {
    let key = TestKey::ed25519();
    let mut fake = Fake::new(&key);
    // The way that asks all three addresses: the API's refusal, then the pages.
    fake.rate_limited = true;
    let server = fake.serve();
    let proxy = Server::start();
    let net = net_through(&proxy);
    let found = check(&net, &server.sources(), "0.1.0", Install::PlainZip).await;
    assert_eq!(proxy.paths(), [""; 0], "loopback asked of the proxy");
    assert!(matches!(&found, Ok(Found::Newer(r)) if r.version == VERSION && !r.notes.is_empty()));

    // By its name too, also with the dot that ends a full name.
    server.route(&api_path(), Reply::ok(format!(r#"{{"tag_name":"{TAG}"}}"#)));
    for name in ["localhost", "localhost."] {
        let mut by_name = server.sources();
        by_name.feed = by_name.feed.replace("127.0.0.1", name);
        let found = check(&net, &by_name, "0.1.0", Install::PlainZip).await;
        assert_eq!(proxy.paths(), [""; 0], "{name} asked of the proxy");
        assert!(matches!(&found, Ok(Found::Newer(_))), "{name}: {found:?}");
    }

    // Any other address: the proxy's to reach (it answers itself here, nothing leaves).
    let feed = "http://example.invalid/latest";
    proxy.route(feed, Reply::ok(format!(r#"{{"tag_name":"{TAG}"}}"#)));
    let away = Sources {
        feed: feed.to_owned(),
        ..server.sources()
    };
    let found = check(&net, &away, "0.1.0", Install::PlainZip).await;
    assert_eq!(proxy.paths(), [feed]);
    assert!(matches!(&found, Ok(Found::Newer(_))), "{found:?}");
}

/// As the app asks: nothing leaves this computer without encryption, whatever address a release
/// names, and no redirect leads from https to http.
#[tokio::test]
async fn the_network_is_only_asked_over_https() {
    let key = TestKey::ed25519();
    let server = Fake::new(&key).serve();
    let proxy = Server::start();
    let system = reqwest::Proxy::all(&proxy.base).unwrap();
    let net = Net::build(Some(system), crate::Ask::Https).unwrap();
    // This computer itself is still asked.
    let here = check(&net, &server.sources(), "0.1.0", Install::PlainZip).await;
    assert!(matches!(here, Ok(Found::Newer(_))), "{here:?}");
    let away = Sources {
        feed: "http://example.invalid/latest".into(),
        ..server.sources()
    };
    let found = check(&net, &away, "0.1.0", Install::PlainZip).await;
    assert!(matches!(found, Err(Error::Http(_))), "{found:?}");
    let assets = [SUMS, SUMS_SIG].map(|n| (n.to_owned(), format!("http://example.invalid/{n}")));
    let dir = tempfile::tempdir().unwrap();
    let progress = Progress::default();
    let got = fetch_with(&net, &assets, "a.zip", dir.path(), &progress, &|_, _| true).await;
    assert!(matches!(got, Err(Error::Http(_))), "{got:?}");
    assert_eq!(proxy.paths(), [""; 0], "asked all the same");

    let refused = |from: &str, to: &str| {
        let url = |s: &str| reqwest::Url::parse(s).unwrap();
        crate::refused(&url(from), &url(to)).is_some()
    };
    assert!(refused("https://a.example/", "http://a.example/"));
    assert!(!refused("https://a.example/", "https://b.example/"));
    assert!(refused("https://a.example/", "https://127.0.0.1/"));
}

#[test]
fn this_computer_is_told_by_the_address() {
    let here = |url: &str| crate::on_this_computer(&reqwest::Url::parse(url).unwrap());
    for url in [
        "http://127.0.0.1:8123/latest.json",
        "https://127.8.9.10/",
        // As browsers and Windows read it: 127.0.0.1.
        "http://127.1/",
        "http://[::1]:8123/",
        "http://[::ffff:127.0.0.1]/",
        "http://LocalHost:8123/",
        "http://localhost.:8123/",
    ] {
        assert!(here(url), "{url}");
    }
    for url in [
        "https://api.github.com/",
        "http://127.0.0.1.example.com/",
        "http://127.0.0.1:80@example.com/",
        "http://localhost.example.com/",
        // Left to the usual way: only `localhost` itself is taken without a lookup.
        "http://app.localhost/",
        "http://localhost../",
        "http://10.0.0.1/",
        "http://0.0.0.0/",
        "http://[::2]/",
    ] {
        assert!(!here(url), "{url}");
    }
}

/// A redirect keeps the way the request went out by, so one between this computer and the
/// network is refused: it would send loopback to the proxy, or another address past it.
#[tokio::test]
async fn a_redirect_between_this_computer_and_the_network_is_refused() {
    let server = Server::start();
    let proxy = Server::start();
    let net = net_through(&proxy);
    let feed = "http://example.invalid/latest";
    let sources = |feed: String| Sources {
        feed,
        ..server.sources()
    };
    server.route("/out", Reply::redirect(feed));
    let out = sources(format!("{}/out", server.base));
    let found = check(&net, &out, "0.1.0", Install::PlainZip).await;
    assert!(
        matches!(&found, Err(Error::Http(e)) if e.is_redirect()),
        "{found:?}"
    );
    assert_eq!(proxy.paths(), [""; 0]);

    proxy.route(feed, Reply::redirect(&format!("{}/in", server.base)));
    let found = check(&net, &sources(feed.to_owned()), "0.1.0", Install::PlainZip).await;
    assert!(
        matches!(&found, Err(Error::Http(e)) if e.is_redirect()),
        "{found:?}"
    );
    assert_eq!(proxy.paths(), [feed], "only the first request");
    assert_eq!(server.paths(), ["/out"], "never asked for the second");
}
