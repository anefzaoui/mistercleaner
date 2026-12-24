//! Reads the data files and checks every entry strictly: a field that isn't known, a range without
//! a proof, a value two tweaks share or a switch that would turn a protection off is a problem, and
//! a file with a problem gives no tweak at all. Every problem is named, not only the first.

use std::collections::HashMap;
use std::fmt;

use mcl_changes::{RegKey, RegRoot, RegValue, RegView, StartType};
use serde::Deserialize;

use crate::guarded;
use crate::model::*;
use crate::{Catalog, PAGES};

/// Something wrong in a data file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The file's area ("privacy").
    pub area: String,
    /// The tweak's id; empty for the file itself.
    pub id: String,
    pub what: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.id.as_str() {
            "" => write!(f, "{}.toml: {}", self.area, self.what),
            id => write!(f, "{}.toml, {id}: {}", self.area, self.what),
        }
    }
}

// The files as they are written. A field that isn't here is an error.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    area: String,
    #[serde(default)]
    tweak: Vec<RawTweak>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct RawTweak {
    id: String,
    name: String,
    does: String,
    loses: String,
    warning: Option<String>,
    page: String,
    group: String,
    #[serde(default)]
    words: Vec<String>,
    #[serde(default)]
    kind: RawKind,
    level: RawLevel,
    after: RawAfter,
    admin: bool,
    settings: Option<String>,
    windows: Vec<RawRange>,
    source: Vec<RawSource>,
    #[serde(default)]
    decided_by: Vec<RawPlace>,
    #[serde(default)]
    registry: Vec<RawValue>,
    #[serde(default)]
    service: Vec<RawService>,
    #[serde(default)]
    task: Vec<RawTask>,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum RawKind {
    #[default]
    Switch,
    Confirm,
    Protection,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum RawLevel {
    Safe,
    Careful,
    Expert,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum RawAfter {
    Nothing,
    Explorer,
    SignOut,
    Restart,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRange {
    from: u32,
    to: Option<u32>,
    #[serde(default)]
    editions: Vec<String>,
    proof: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSource {
    url: String,
    licence: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPlace {
    key: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct RawValue {
    key: String,
    name: String,
    /// The 32-bit programs' view of the key (`WOW6432Node`).
    #[serde(default)]
    view32: bool,
    kind: String,
    on: toml::Value,
    off: toml::Value,
    #[serde(default)]
    also_on: Vec<toml::Value>,
    #[serde(default)]
    also_off: Vec<toml::Value>,
    #[serde(default)]
    policy: bool,
    from: Option<u32>,
    to: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct RawService {
    name: String,
    on: RawStart,
    off: RawStart,
    #[serde(default)]
    also_on: Vec<RawStart>,
    #[serde(default)]
    also_off: Vec<RawStart>,
    from: Option<u32>,
    to: Option<u32>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum RawStart {
    Automatic,
    AutomaticDelayed,
    Manual,
    Disabled,
}

impl From<RawStart> for StartType {
    fn from(s: RawStart) -> StartType {
        match s {
            RawStart::Automatic => StartType::Automatic,
            RawStart::AutomaticDelayed => StartType::AutomaticDelayed,
            RawStart::Manual => StartType::Manual,
            RawStart::Disabled => StartType::Disabled,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTask {
    path: String,
    on: RawEnabled,
    off: RawEnabled,
    from: Option<u32>,
    to: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum RawEnabled {
    Enabled,
    Disabled,
}

/// Reads the files, each with its area's name. Either every entry of every file is right, or every
/// problem is said.
pub fn read(files: &[(&str, &str)]) -> Result<Catalog, Vec<Problem>> {
    let mut problems = Vec::new();
    let mut tweaks: Vec<Tweak> = Vec::new();
    // Who has each id, and who owns each thing that is changed.
    let mut ids: HashMap<String, String> = HashMap::new();
    let mut owners: HashMap<String, (String, String)> = HashMap::new();
    for (area, text) in files {
        let mut say = |id: &str, what: String| {
            problems.push(Problem {
                area: (*area).to_owned(),
                id: id.to_owned(),
                what,
            });
        };
        let raw: RawFile = match toml::from_str(text) {
            Ok(raw) => raw,
            Err(e) => {
                say("", e.to_string());
                continue;
            }
        };
        if raw.area != *area {
            say("", format!("its area is {:?}", raw.area));
        }
        for raw in raw.tweak {
            let id = raw.id.clone();
            let mut wrong = Vec::new();
            let tweak = tweak(raw, &mut wrong);
            if let Some(before) = ids.insert(id.clone(), (*area).to_owned()) {
                wrong.push(format!("the id is already used in {before}.toml"));
            }
            for step in &tweak.steps {
                let owned = owned(&step.what);
                match owners.get(&owned) {
                    Some((other, _)) if *other != id => {
                        wrong.push(format!("{owned} is already set by {other}: one owner each"));
                    }
                    _ => {
                        owners.insert(owned, (id.clone(), (*area).to_owned()));
                    }
                }
            }
            for what in wrong {
                say(&id, what);
            }
            tweaks.push(tweak);
        }
    }
    problems.extend(lost_with_a_key(&tweaks, &ids));
    if problems.is_empty() {
        Ok(Catalog { tweaks })
    } else {
        Err(problems)
    }
}

/// A key that goes when a tweak is switched off holds nothing any step sets but its own value.
fn lost_with_a_key(tweaks: &[Tweak], areas: &HashMap<String, String>) -> Vec<Problem> {
    let values = || {
        tweaks.iter().flat_map(|t| {
            t.steps.iter().filter_map(move |s| match &s.what {
                What::Value { place, off, .. } => Some((t, place, off)),
                _ => None,
            })
        })
    };
    let mut out = Vec::new();
    for (owner, whole, _) in values().filter(|(_, _, off)| **off == Set::NoKey) {
        for (t, place, _) in values() {
            let same = place.key == whole.key && place.name.eq_ignore_ascii_case(&whole.name);
            if place.key.is_within(&whole.key) && !same {
                out.push(Problem {
                    area: areas.get(&t.id).cloned().unwrap_or_default(),
                    id: t.id.clone(),
                    what: format!(
                        "{place} is in a key that {} takes away when it is switched off",
                        owner.id
                    ),
                });
            }
        }
    }
    out
}

/// What a step changes, in one spelling.
fn owned(what: &What) -> String {
    match what {
        What::Value { place, .. } => format!("{}, {}", place.key, place.name).to_lowercase(),
        What::Service { name, .. } => format!("the service {}", name.to_lowercase()),
        What::Task { path, .. } => format!("the task {}", path.to_lowercase()),
    }
}

fn tweak(raw: RawTweak, wrong: &mut Vec<String>) -> Tweak {
    check_id(&raw.id, wrong);
    check_words(&raw, wrong);
    match PAGES.iter().find(|p| p.id == raw.page) {
        // The page of Windows' own parts (features, capabilities) lists them itself.
        None if raw.page == "components" => wrong.push(
            "the page \"components\" shows Windows' own parts and holds no tweak: pick another"
                .to_owned(),
        ),
        None => wrong.push(format!("there is no page {:?}", raw.page)),
        Some(p) if !p.groups.contains(&raw.group.as_str()) => wrong.push(format!(
            "the page {:?} has no group {:?}; it has {:?}",
            raw.page, raw.group, p.groups
        )),
        Some(_) => {}
    }
    let windows = ranges(raw.windows, wrong);
    let sources = sources(raw.source, wrong);
    let mut steps = Vec::new();
    for v in raw.registry {
        steps.push(value_step(v, wrong));
    }
    for s in raw.service {
        steps.push(service_step(s, wrong));
    }
    for t in raw.task {
        steps.push(task_step(t, wrong));
    }
    if steps.is_empty() {
        wrong.push("it has no step: no registry value, service or task".to_owned());
    }
    check_steps(&steps, &windows, wrong);
    let decided_by = raw
        .decided_by
        .iter()
        .map(|p| Place {
            key: key(&p.key, false, wrong),
            name: p.name.clone(),
        })
        .collect::<Vec<_>>();
    for p in &decided_by {
        if !is_policy(&p.key) && !is_mdm(&p.key) {
            wrong.push(format!("decided-by {p} isn't under a policy key"));
        }
        let own = |s: &Step| matches!(&s.what, What::Value { place, .. } if place.key == p.key && place.name.eq_ignore_ascii_case(&p.name));
        if steps.iter().any(own) {
            wrong.push(format!(
                "decided-by {p} is what the tweak sets itself: it would always say a policy decides"
            ));
        }
    }
    let kind = match raw.kind {
        RawKind::Switch => Kind::Switch,
        RawKind::Confirm => Kind::Confirm,
        RawKind::Protection => Kind::Protection,
    };
    let level = match raw.level {
        RawLevel::Safe => Level::Safe,
        RawLevel::Careful => Level::Careful,
        RawLevel::Expert => Level::Expert,
    };
    let tweak = Tweak {
        id: raw.id,
        name: raw.name,
        does: raw.does,
        loses: raw.loses,
        warning: raw.warning,
        page: raw.page,
        group: raw.group,
        words: raw.words,
        kind,
        level,
        after: match raw.after {
            RawAfter::Nothing => After::Nothing,
            RawAfter::Explorer => After::Explorer,
            RawAfter::SignOut => After::SignOut,
            RawAfter::Restart => After::Restart,
        },
        admin: raw.admin,
        windows,
        sources,
        settings: raw.settings,
        decided_by,
        steps,
    };
    check_whole(&tweak, wrong);
    tweak
}

fn check_id(id: &str, wrong: &mut Vec<String>) {
    let fits = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    if !(3..=60).contains(&id.len())
        || !id.chars().all(fits)
        || id.starts_with('-')
        || id.ends_with('-')
        || id.contains("--")
    {
        wrong.push("an id is 3 to 60 lower-case letters, digits and single dashes".to_owned());
    }
}

/// The words people read: each there, on one line, a name without a full stop, a sentence with one.
fn check_words(raw: &RawTweak, wrong: &mut Vec<String>) {
    let mut check = |field: &str, words: &str, most: usize, sentence: bool| {
        if words.trim().is_empty() || words.trim() != words || words.contains("  ") {
            wrong.push(format!("{field} is empty, or has spaces too many"));
        }
        if words.chars().any(char::is_control) {
            wrong.push(format!("{field} has a line end or a control character"));
        }
        if words.chars().count() > most {
            wrong.push(format!("{field} is longer than {most} characters"));
        }
        if sentence != words.ends_with('.') {
            let what = if sentence {
                "a sentence: it ends with a full stop"
            } else {
                "a short name: no full stop"
            };
            wrong.push(format!("{field} is {what}"));
        }
    };
    check("name", &raw.name, 60, false);
    check("does", &raw.does, 200, true);
    check("loses", &raw.loses, 200, true);
    if let Some(w) = &raw.warning {
        check("warning", w, 300, true);
    }
    for w in &raw.words {
        check("words", w, 40, false);
    }
    if let Some(s) = &raw.settings
        && !(s.starts_with("ms-settings:") || s.starts_with("windowsdefender:"))
    {
        wrong.push("settings is an address of Windows' own (ms-settings:...)".to_owned());
    }
}

/// The first builds of the Windows Mister Cleaner runs on; what lies between is no Windows.
const FIRST_BUILD: u32 = 7601;

fn ranges(raw: Vec<RawRange>, wrong: &mut Vec<String>) -> Vec<Range> {
    if raw.is_empty() {
        wrong.push("windows is empty: name at least one range".to_owned());
    }
    let mut out: Vec<Range> = Vec::new();
    for r in raw {
        if r.from < FIRST_BUILD || r.to.is_some_and(|to| to < r.from) {
            wrong.push(format!(
                "the range from {} to {:?} isn't one ({FIRST_BUILD} is Windows 7 SP1)",
                r.from, r.to
            ));
        }
        let mut editions = Vec::new();
        for e in &r.editions {
            match e.as_str() {
                "home" => editions.push(Edition::Home),
                "pro" => editions.push(Edition::Pro),
                "enterprise" => editions.push(Edition::Enterprise),
                "education" => editions.push(Edition::Education),
                e => wrong.push(format!(
                    "there is no edition {e:?}: home, pro, enterprise, education"
                )),
            }
        }
        let after = |start: &str| {
            let rest = r.proof.strip_prefix(start)?.trim();
            (!rest.is_empty()).then(|| rest.to_owned())
        };
        let proof = if let Some(what) = after("tried:") {
            Proof::Tried(what)
        } else if let Some(what) = after("to check:") {
            Proof::ToCheck(what)
        } else {
            let microsoft = [
                "https://learn.microsoft.com/",
                "https://support.microsoft.com/",
                "https://www.microsoft.com/",
                "https://devblogs.microsoft.com/",
                "https://blogs.windows.com/",
                "https://techcommunity.microsoft.com/",
            ];
            if !microsoft.iter().any(|m| r.proof.starts_with(m)) {
                wrong.push(format!(
                    "the proof {:?} is none: a page of Microsoft's, \"tried: <which Windows>\" or \
                     \"to check: <what is missing>\"",
                    r.proof
                ));
            }
            Proof::Page(r.proof)
        };
        let range = Range {
            from: r.from,
            to: r.to,
            editions,
            proof,
        };
        if out.iter().any(|o| {
            meet((o.from, o.to), (range.from, range.to))
                && (o.editions.is_empty()
                    || range.editions.is_empty()
                    || o.editions.iter().any(|e| range.editions.contains(e)))
        }) {
            wrong.push(format!("two ranges both hold build {}", range.from));
        }
        out.push(range);
    }
    out
}

/// Whether two ranges of builds have one in common.
fn meet(a: (u32, Option<u32>), b: (u32, Option<u32>)) -> bool {
    a.0 <= b.1.unwrap_or(u32::MAX) && b.0 <= a.1.unwrap_or(u32::MAX)
}

/// Licences GPL-3.0-or-later can take data from.
const LICENCES: &[&str] = &[
    "0BSD",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "CC-BY-4.0",
    "CC0-1.0",
    "GPL-3.0-only",
    "GPL-3.0-or-later",
    "ISC",
    "MIT",
    "MPL-2.0",
    "Unlicense",
];

fn sources(raw: Vec<RawSource>, wrong: &mut Vec<String>) -> Vec<Source> {
    if raw.is_empty() {
        wrong.push("it has no source".to_owned());
    }
    raw.into_iter()
        .map(|s| {
            if !s.url.starts_with("https://") {
                wrong.push(format!("the source {:?} isn't an https address", s.url));
            }
            let licence = match s.licence.as_str() {
                "facts" => Licence::Facts,
                l => {
                    if !LICENCES.contains(&l) {
                        wrong.push(format!(
                            "the licence {l:?} is neither \"facts\" nor one we can take from: {LICENCES:?}"
                        ));
                    }
                    Licence::Adapted(l.to_owned())
                }
            };
            Source {
                url: s.url,
                licence,
            }
        })
        .collect()
}

/// A key as the files write it: `HKLM\...` or `HKCU\...`.
fn key(text: &str, view32: bool, wrong: &mut Vec<String>) -> RegKey {
    let (root, path) = text.split_once('\\').unwrap_or((text, ""));
    let root = match root {
        "HKLM" => RegRoot::LocalMachine,
        "HKCU" => RegRoot::CurrentUser,
        _ => {
            wrong.push(format!(
                "the key {text:?} doesn't start with HKLM\\ or HKCU\\"
            ));
            RegRoot::CurrentUser
        }
    };
    let parts: Vec<&str> = path.split('\\').collect();
    if parts.len() < 2 || parts.iter().any(|p| p.is_empty() || p.trim() != *p) {
        wrong.push(format!(
            "the key {text:?} isn't written in full, or has a stray \\ or space"
        ));
    }
    if parts.iter().any(|p| p.eq_ignore_ascii_case("WOW6432Node")) {
        wrong.push(format!(
            "{text:?}: write the key without WOW6432Node, and view32 = true"
        ));
    }
    if parts
        .iter()
        .any(|p| p.to_ascii_lowercase().starts_with("controlset0"))
    {
        wrong.push(format!("{text:?}: write CurrentControlSet"));
    }
    let view = if view32 {
        RegView::Bits32
    } else {
        RegView::Native
    };
    RegKey::new(root, path).in_view(view)
}

/// Whether a key is one of Windows' two places for policies. Only an administrator can write in
/// either, the person's own too.
pub(crate) fn is_policy(key: &RegKey) -> bool {
    let path = format!("{}\\", key.path.to_ascii_lowercase());
    path.starts_with("software\\policies\\")
        || path.starts_with("software\\microsoft\\windows\\currentversion\\policies\\")
}

/// Whether a key is in Windows' copy of what an organisation set over the internet (MDM). Only
/// read: a change there is overwritten, and changes nothing else.
fn is_mdm(key: &RegKey) -> bool {
    key.root == RegRoot::LocalMachine
        && format!("{}\\", key.path.to_ascii_lowercase())
            .starts_with("software\\microsoft\\policymanager\\")
}

/// Whether a change to this key takes an administrator's rights.
pub(crate) fn takes_admin(key: &RegKey) -> bool {
    key.root != RegRoot::CurrentUser || is_policy(key)
}

const NOT_THERE: &str = "not there";
const KEY_NOT_THERE: &str = "key not there";

/// A value as the files write it, of the kind the step names.
fn set(kind: &str, v: &toml::Value) -> Result<Set, String> {
    use toml::Value as V;
    if let V::String(s) = v {
        if s == NOT_THERE {
            return Ok(Set::NoValue);
        }
        if s == KEY_NOT_THERE {
            return Ok(Set::NoKey);
        }
    }
    let bad = || Err(format!("{v} isn't a value of kind {kind:?}"));
    let texts = |s: &str| !s.contains('\0');
    Ok(Set::Value(match (kind, v) {
        ("dword", V::Integer(n)) => match u32::try_from(*n) {
            Ok(n) => RegValue::dword(n),
            Err(_) => return bad(),
        },
        ("qword", V::Integer(n)) => match u64::try_from(*n) {
            Ok(n) => RegValue::qword(n),
            Err(_) => return bad(),
        },
        ("text", V::String(s)) if texts(s) => RegValue::sz(s),
        ("expandable", V::String(s)) if texts(s) => RegValue {
            kind: RegValue::EXPAND_SZ,
            ..RegValue::sz(s)
        },
        ("list", V::Array(a)) => {
            let mut data = Vec::new();
            for line in a {
                match line {
                    V::String(s) if !s.is_empty() && texts(s) => data.extend(RegValue::sz(s).data),
                    _ => return bad(),
                }
            }
            data.extend([0, 0]);
            RegValue {
                kind: RegValue::MULTI_SZ,
                data,
            }
        }
        ("binary", V::String(s)) => match bytes(s) {
            Some(data) => RegValue {
                kind: RegValue::BINARY,
                data,
            },
            None => return bad(),
        },
        ("dword" | "qword" | "text" | "expandable" | "list" | "binary", _) => return bad(),
        _ => {
            return Err(format!(
                "there is no kind {kind:?}: dword, qword, text, expandable, list, binary"
            ));
        }
    }))
}

/// "90 12 03": bytes in hexadecimal with a space between two.
fn bytes(s: &str) -> Option<Vec<u8>> {
    s.split(' ')
        .map(|b| {
            let two = b.len() == 2 && b.bytes().all(|c| c.is_ascii_hexdigit());
            two.then(|| u8::from_str_radix(b, 16).ok()).flatten()
        })
        .collect()
}

fn value_step(raw: RawValue, wrong: &mut Vec<String>) -> Step {
    let place = Place {
        key: key(&raw.key, raw.view32, wrong),
        name: raw.name,
    };
    let mut one = |v: &toml::Value| {
        set(&raw.kind, v).unwrap_or_else(|e| {
            wrong.push(format!("{place}: {e}"));
            Set::NoValue
        })
    };
    let (on, off) = (one(&raw.on), one(&raw.off));
    let also_on: Vec<Set> = raw.also_on.iter().map(&mut one).collect();
    let also_off: Vec<Set> = raw.also_off.iter().map(&mut one).collect();
    differ(&place.to_string(), &on, &off, &also_on, &also_off, wrong);
    if on == Set::NoKey || also_on.contains(&Set::NoKey) || also_off.contains(&Set::NoKey) {
        wrong.push(format!("{place}: only off can be {KEY_NOT_THERE:?}"));
    }
    // Deleting a key takes all that is in it along: only where nothing but the tweak puts one.
    let path = place.key.path.to_ascii_lowercase();
    let own_class = place.key.root == RegRoot::CurrentUser
        && path.starts_with("software\\classes\\")
        && path.split('\\').count() >= 4;
    if off == Set::NoKey && !own_class {
        wrong.push(format!(
            "{place}: {KEY_NOT_THERE:?} is only for a class under HKCU\\Software\\Classes"
        ));
    }
    if is_mdm(&place.key) {
        wrong.push(format!(
            "{place}: PolicyManager is only read (decided-by), never set"
        ));
    }
    let policy = is_policy(&place.key);
    if policy != raw.policy {
        wrong.push(format!("{place}: policy has to be {policy}"));
    }
    if path.starts_with("system\\currentcontrolset\\services\\")
        && path.split('\\').count() == 4
        && ["start", "delayedautostart"].contains(&place.name.to_ascii_lowercase().as_str())
    {
        wrong.push(format!(
            "{place}: a service's start is a [[tweak.service]] step"
        ));
    }
    Step {
        from: raw.from,
        to: raw.to,
        what: What::Value {
            place,
            policy,
            on,
            off,
            also_on,
            also_off,
        },
    }
}

/// On and off are two things, and nothing counts as both.
fn differ<T: PartialEq>(
    what: &str,
    on: &T,
    off: &T,
    also_on: &[T],
    also_off: &[T],
    wrong: &mut Vec<String>,
) {
    if on == off || also_on.contains(off) || also_off.contains(on) {
        wrong.push(format!("{what}: on and off are the same"));
    }
    if also_on.iter().any(|v| also_off.contains(v))
        || also_on.contains(on)
        || also_off.contains(off)
    {
        wrong.push(format!("{what}: a value is named twice"));
    }
}

fn service_step(raw: RawService, wrong: &mut Vec<String>) -> Step {
    let fits = |c: char| c.is_ascii_alphanumeric() || "_-.".contains(c);
    if raw.name.is_empty() || !raw.name.chars().all(fits) {
        wrong.push(format!(
            "{:?} isn't a service's own name (as `sc query` gives it)",
            raw.name
        ));
    }
    let (on, off) = (StartType::from(raw.on), StartType::from(raw.off));
    let also = |v: Vec<RawStart>| v.into_iter().map(StartType::from).collect::<Vec<_>>();
    let (also_on, also_off) = (also(raw.also_on), also(raw.also_off));
    differ(&raw.name, &on, &off, &also_on, &also_off, wrong);
    Step {
        from: raw.from,
        to: raw.to,
        what: What::Service {
            name: raw.name,
            on,
            off,
            also_on,
            also_off,
        },
    }
}

fn task_step(raw: RawTask, wrong: &mut Vec<String>) -> Step {
    let parts: Vec<&str> = raw.path.split('\\').collect();
    if parts.len() < 2 || !parts[0].is_empty() || parts[1..].iter().any(|p| p.trim().is_empty()) {
        wrong.push(format!(
            "{:?} isn't a task's full path (\\Folder\\Name)",
            raw.path
        ));
    }
    if raw.on == raw.off {
        wrong.push(format!("{}: on and off are the same", raw.path));
    }
    Step {
        from: raw.from,
        to: raw.to,
        what: What::Task {
            path: raw.path,
            on: raw.on == RawEnabled::Enabled,
        },
    }
}

/// Each step's builds lie within the tweak's, and two steps for one thing never meet.
fn check_steps(steps: &[Step], windows: &[Range], wrong: &mut Vec<String>) {
    let builds = |s: &Step| (s.from.unwrap_or(0), s.to);
    for (i, step) in steps.iter().enumerate() {
        if step.to.is_some_and(|to| to < step.from.unwrap_or(0))
            || !windows.iter().any(|w| meet(builds(step), (w.from, w.to)))
        {
            wrong.push(format!(
                "the step for {} is for no Windows",
                owned(&step.what)
            ));
        }
        if steps[..i]
            .iter()
            .any(|s| owned(&s.what) == owned(&step.what) && meet(builds(s), builds(step)))
        {
            wrong.push(format!("{} is set twice", owned(&step.what)));
        }
    }
}

/// What only the whole entry shows: its rights, its question, and the protections.
fn check_whole(t: &Tweak, wrong: &mut Vec<String>) {
    let admin = t.steps.iter().any(|s| match &s.what {
        What::Value { place, .. } => takes_admin(&place.key),
        What::Service { .. } | What::Task { .. } => true,
    });
    if admin != t.admin {
        wrong.push(format!(
            "admin has to be {admin}, from what its steps change"
        ));
    }
    if t.kind == Kind::Confirm && t.warning.is_none() {
        wrong.push("a switch that asks first needs its warning".to_owned());
    }
    if t.level == Level::Safe && t.warning.is_some() && t.kind != Kind::Protection {
        wrong.push("what needs a warning isn't safe".to_owned());
    }
    if t.kind == Kind::Protection {
        for step in &t.steps {
            if let Err(why) = guarded::turns_on(&step.what) {
                wrong.push(format!("the protection {} {why}", owned(&step.what)));
            }
        }
        return;
    }
    for step in &t.steps {
        match guarded::look(&step.what) {
            guarded::Guard::Never(why) => wrong.push(format!(
                "{} {why}: Mister Cleaner never turns a protection off (only kind = \"protection\")",
                owned(&step.what)
            )),
            guarded::Guard::Warn(why) if t.warning.is_none() => {
                wrong.push(format!("{} {why}: it needs a warning", owned(&step.what)));
            }
            _ => {}
        }
    }
}
