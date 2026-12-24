//! Options > Cookies: the sites whose cookies stay, and which sites a browser's files have cookies
//! of.
//!
//! A browser has all its cookies in one file. Mister Cleaner can't take single ones out yet, so a
//! file with a cookie to keep stays whole ([`Jar`]), with the files that belong to it. A file that
//! can't be read stays too. What will edit such a file later asks [`Keep::keeps`] for each cookie.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use mcl_cleaners::model::EntryKind;
use mcl_cleaners::pattern::Dialect;
use mcl_cleaners::{
    Env, FileRule, FolderPolicy, Item, KeepsFile, NotProtected, Options, OwnFolders, RegistryView,
    Rule, Target,
};
use serde_json::Value;

use crate::paths::Wrong;
use crate::{Kept, List, sqlite};

/// A site, as the list has it and as browsers write it: lower case, without a dot before or after it,
/// other letters than a to z in the form names on the internet have (`xn--bcher-kva.example`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Site(String);

impl Site {
    /// From a site's name or its address.
    pub fn new(text: &str) -> Result<Site, Wrong> {
        let text = text.trim();
        let text = text.split_once("://").map_or(text, |(_, rest)| rest);
        let host = text.split(['/', '?', '#']).next().unwrap_or_default();
        // An IPv6 address has colons of its own.
        let host = match host.starts_with('[') {
            true => host.split_inclusive(']').next().unwrap_or(host),
            false => host.split(':').next().unwrap_or(host),
        };
        let host = host.strip_prefix("*.").unwrap_or(host);
        let host = host.trim_start_matches('.');
        if host.is_empty() {
            return Err(Wrong::Empty);
        }
        let host = as_browsers(host).ok_or(Wrong::NotASite)?;
        let fits = !host.is_empty()
            && host.len() <= 253
            && !host.contains("..")
            && !host.ends_with('.')
            && host.chars().all(|c| {
                c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '[' | ']' | ':')
            });
        match fits {
            true => Ok(Site(host)),
            false => Err(Wrong::NotASite),
        }
    }

    pub fn name(&self) -> &str {
        &self.0
    }

    /// The name as a person reads it, in its own letters.
    pub fn shown(&self) -> String {
        match idna::domain_to_unicode(&self.0) {
            (shown, Ok(())) => shown,
            _ => self.0.clone(),
        }
    }
}

/// `host` as browsers write it: see [`Site`]. None when no site can have the name.
fn as_browsers(host: &str) -> Option<String> {
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.starts_with('[') {
        return Some(host.to_ascii_lowercase());
    }
    idna::domain_to_ascii(host).ok()
}

impl Kept for Site {
    fn read(value: &Value) -> Option<Site> {
        // As it was written: anything else could mean another site.
        let text = value.as_str()?;
        Site::new(text).ok().filter(|s| s.0 == text)
    }

    fn write(&self) -> Value {
        Value::String(self.0.clone())
    }
}

/// Which cookies stay.
#[derive(Clone, Debug, Default)]
pub struct Keep {
    sites: BTreeSet<String>,
    /// An entry wasn't understood: every cookie stays.
    all: bool,
}

impl Keep {
    pub fn new(list: &List<Site>) -> Keep {
        Keep {
            sites: list.known().map(|s| s.0.clone()).collect(),
            all: list.has_unknown(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.sites.is_empty() && !self.all
    }

    /// Whether a cookie of `host` stays, the host as the browser writes it: with a dot before it when
    /// the cookie goes to the sites below it too.
    ///
    /// To keep a site is to keep each cookie the browser would send to it or to a site below it:
    /// for `mail.example.com`, also the one of `.example.com`, which often is the one that signs in.
    pub fn keeps(&self, host: &str) -> bool {
        if self.all {
            return true;
        }
        if self.sites.is_empty() {
            return false;
        }
        let host = host.trim();
        let (name, wide) = match host.strip_prefix('.') {
            Some(rest) => (rest, true),
            None => (host, false),
        };
        // A name no site can have is compared as it is.
        let name = as_browsers(name).unwrap_or_else(|| name.to_lowercase());
        let name = name.as_str();
        let below = |site: &str, top: &str| {
            site.strip_suffix(top)
                .is_some_and(|start| start.is_empty() || start.ends_with('.'))
        };
        self.sites
            .iter()
            .any(|kept| below(name, kept) || (wide && below(kept, name)))
    }
}

/// Why a file's cookies aren't known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NotRead {
    /// The browser has it open and lets nobody read it.
    InUse,
    /// Windows doesn't allow it.
    NoAccess,
    TooLarge,
    /// The file isn't as expected, or a change to it isn't finished.
    NotUnderstood,
}

/// The largest cookie file that is read.
const LARGEST: u64 = 256 << 20;

fn read(path: &Path) -> Result<Vec<u8>, NotRead> {
    let why = |e: std::io::Error| match e.raw_os_error() {
        // Another program has it open, or a part of it locked.
        Some(32 | 33) => NotRead::InUse,
        _ => NotRead::NoAccess,
    };
    let file = fs::File::open(path).map_err(why)?;
    let mut bytes = Vec::new();
    // By what is read, not by the size it says: it can grow meanwhile.
    file.take(LARGEST + 1)
        .read_to_end(&mut bytes)
        .map_err(why)?;
    match bytes.len() as u64 > LARGEST {
        true => Err(NotRead::TooLarge),
        false => Ok(bytes),
    }
}

/// `path` with `end` after its name.
fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(end);
    path.with_file_name(name)
}

/// The ends of the files SQLite has beside a database.
const SIDES: [&str; 3] = ["-journal", "-wal", "-shm"];

/// How a file's cookies are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// Chromium's and Firefox's database.
    Database,
    /// A list with a line for each, from older programs (`cookies.txt`).
    Lines,
    /// Internet Explorer's: a file for each site or so.
    Explorer,
}

/// The cookie file `path` is, or belongs to; none for any other file. By its name alone.
fn jar_of(path: &Path) -> Option<(Form, PathBuf)> {
    let name = path.file_name()?.to_str()?;
    let lower = name.to_ascii_lowercase();
    let main = SIDES
        .iter()
        .find_map(|end| lower.strip_suffix(end))
        .unwrap_or(&lower);
    // "Extension Cookies", "Safe Browsing Cookies", and Firefox's copies (cookies.sqlite.bak).
    if main == "cookies" || main.ends_with(" cookies") || main.starts_with("cookies.sqlite") {
        // A name in ASCII has the same length in both letter cases; `lower` kept the others.
        return Some((Form::Database, path.with_file_name(&name[..main.len()])));
    }
    if lower == "cookies.txt" {
        return Some((Form::Lines, path.to_path_buf()));
    }
    let in_folder = |wanted: &str| {
        path.ancestors()
            .skip(1)
            .take(3)
            .filter_map(|a| a.file_name())
            .any(|n| n.eq_ignore_ascii_case(wanted))
    };
    let explorers = in_folder("INetCookies")
        || (in_folder("Cookies") && (lower.ends_with(".txt") || lower.ends_with(".cookie")));
    // Its own notes about the folder hold no cookie.
    let notes = matches!(
        lower.as_str(),
        "container.dat" | "index.dat" | "desktop.ini" | "deprecated.cookie"
    );
    (explorers && !notes).then(|| (Form::Explorer, path.to_path_buf()))
}

/// The host of each cookie in the file at `path`, as the browser writes it.
pub fn hosts(path: &Path) -> Result<Vec<String>, NotRead> {
    let (form, path) = jar_of(path).ok_or(NotRead::NotUnderstood)?;
    match form {
        Form::Database => database(&path),
        Form::Lines => lines(&read(&path)?),
        Form::Explorer => explorer(&read(&path)?),
    }
}

fn database(path: &Path) -> Result<Vec<String>, NotRead> {
    let side = |end: &str| {
        let file = beside(path, end);
        match read(&file) {
            Err(NotRead::NoAccess)
                if fs::symlink_metadata(&file).is_err_and(|e| e.kind() == ErrorKind::NotFound) =>
            {
                Ok(Vec::new())
            }
            other => other,
        }
    };
    // Between the two readings of the log nothing was written: the three belong together.
    let wal = side("-wal")?;
    let db = read(path)?;
    // A journal with something in it: a change was cut off, and the database isn't whole without it.
    if side("-journal")?.iter().any(|b| *b != 0) {
        return Err(NotRead::NotUnderstood);
    }
    if side("-wal")? != wal {
        return Err(NotRead::InUse);
    }
    if db.is_empty() && wal.is_empty() {
        return Ok(Vec::new());
    }
    sqlite::column(&db, &wal, "cookies", "host_key")
        .or_else(|_| sqlite::column(&db, &wal, "moz_cookies", "host"))
        .map_err(|_| NotRead::NotUnderstood)
}

/// Netscape's form: seven fields apart by tabs, the site first. A line that starts with `#` is a
/// remark, unless it says that the cookie is for the browser only.
fn lines(bytes: &[u8]) -> Result<Vec<String>, NotRead> {
    let text = std::str::from_utf8(bytes).map_err(|_| NotRead::NotUnderstood)?;
    let mut out = Vec::new();
    for line in text.lines().map(|l| l.trim_end_matches('\r')) {
        let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split('\t');
        let host = fields.next().unwrap_or_default();
        if fields.count() < 5 || host.is_empty() {
            return Err(NotRead::NotUnderstood);
        }
        out.push(host.to_owned());
    }
    Ok(out)
}

/// Internet Explorer's form: for each cookie eight lines (name, value, site and path, four numbers
/// after a flag) and a `*`. Its site counts for the ones below it too.
fn explorer(bytes: &[u8]) -> Result<Vec<String>, NotRead> {
    // The value can be in any code page; the rest is plain.
    let text = String::from_utf8_lossy(bytes);
    let mut out = Vec::new();
    let mut one: Vec<&str> = Vec::new();
    for line in text.lines() {
        if line.trim_end() != "*" {
            one.push(line);
            continue;
        }
        let host = one
            .get(2)
            .and_then(|l| l.split('/').next())
            .map(str::trim)
            .filter(|h| !h.is_empty() && !h.contains(char::is_whitespace))
            .ok_or(NotRead::NotUnderstood)?;
        out.push(format!(".{host}"));
        one.clear();
    }
    match one.iter().all(|l| l.trim().is_empty()) && !out.is_empty() {
        true => Ok(out),
        false => Err(NotRead::NotUnderstood),
    }
}

/// Keeps the cookie files that hold a cookie to keep (`mcl_cleaners::Person`).
#[derive(Debug)]
pub struct Jar(Keep);

impl Jar {
    pub fn new(list: &List<Site>) -> Jar {
        Jar(Keep::new(list))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl KeepsFile for Jar {
    fn asks_about(&self, path: &Path) -> bool {
        jar_of(path).is_some()
    }

    /// The files beside a database have its own answer: one without the others would lose cookies.
    fn keeps(&self, path: &Path) -> bool {
        !self.0.is_empty()
            && (self.0.all
                || hosts(path).map_or(true, |all| all.iter().any(|host| self.0.keeps(host))))
    }
}

/// What the browsers' files have cookies of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub sites: Vec<FoundSite>,
    /// The browsers that have a file that couldn't be read, and why.
    pub not_read: Vec<(String, NotRead)>,
}

/// A site some browser has cookies of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundSite {
    pub site: Site,
    pub cookies: u64,
    /// The browsers' names, in order.
    pub browsers: Vec<String>,
}

/// The cookie files of the account of `env`: the ones the definitions' items clean, found the way
/// Analyze finds them (no link followed, Mister Cleaner's own folders left alone), each with the name
/// of its browser.
pub fn files(
    defs: &[Item],
    env: &Env,
    registry: &dyn RegistryView,
    own: &OwnFolders,
) -> Result<Vec<(String, PathBuf)>, NotProtected> {
    let items: Vec<Item> = defs.iter().filter_map(only_cookies).collect();
    let refs: Vec<&Item> = items.iter().collect();
    let analysis = mcl_cleaners::analyze(&refs, env, registry, own, &Options::default())?;
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for (item, report) in items.iter().zip(&analysis.items) {
        for target in &report.targets {
            if let Target::File { path, .. } = target
                && let Some((_, main)) = jar_of(path)
                && seen.insert(main.to_string_lossy().to_lowercase())
            {
                out.push((item.application.clone(), main));
            }
        }
    }
    Ok(out)
}

/// `item` with only what names cookie files, each as a file to list; none when it has none.
fn only_cookies(item: &Item) -> Option<Item> {
    let rules: Vec<Rule> = item
        .rules
        .iter()
        .filter_map(|rule| match rule {
            Rule::InFile { command, path, .. } if command == "cookie" => {
                let (folder, name) = path.rsplit_once(['/', '\\'])?;
                Some(Rule::Files(FileRule {
                    folder: folder.to_owned(),
                    names: vec![name.to_owned()],
                    recurse: false,
                    folders: FolderPolicy::Keep,
                    only: Some(EntryKind::File),
                    filter: Default::default(),
                    truncate: false,
                    dialect: Dialect::CleanerMl,
                }))
            }
            Rule::Files(r) => {
                let last = r.folder.trim_end_matches(['/', '\\']);
                let last = last.rsplit(['/', '\\']).next().unwrap_or_default();
                let folder = ["cookies", "inetcookies"]
                    .iter()
                    .any(|n| last.eq_ignore_ascii_case(n));
                folder.then(|| rule.clone())
            }
            _ => None,
        })
        .collect();
    // A browser's part of the definitions: games' and players' own cookies aren't sites to choose.
    let browser = item.id.starts_with("bleachbit/") || item.id.starts_with("cleanerml/");
    (browser && !rules.is_empty()).then(|| Item {
        rules,
        excludes: Vec::new(),
        ..item.clone()
    })
}

/// The sites in `files`, by name. `more` says whether to go on.
pub fn found(files: &[(String, PathBuf)], more: &dyn Fn() -> bool) -> Found {
    let mut sites: BTreeMap<Site, (u64, BTreeSet<String>)> = BTreeMap::new();
    let mut not_read = BTreeSet::new();
    for (browser, path) in files {
        if !more() {
            break;
        }
        match hosts(path) {
            Ok(hosts) => {
                for site in hosts.iter().filter_map(|h| Site::new(h).ok()) {
                    let entry = sites.entry(site).or_default();
                    entry.0 += 1;
                    entry.1.insert(browser.clone());
                }
            }
            Err(why) => {
                not_read.insert((browser.clone(), why));
            }
        }
    }
    Found {
        sites: sites
            .into_iter()
            .map(|(site, (cookies, browsers))| FoundSite {
                site,
                cookies,
                browsers: browsers.into_iter().collect(),
            })
            .collect(),
        not_read: not_read.into_iter().collect(),
    }
}
