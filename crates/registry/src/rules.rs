//! The rule of each check: where it looks, and when an entry there leads nowhere.

use mcl_changes::{NamedValue, RegKey, RegRoot, RegTree, RegValue, RegView};

use crate::classes::{class, type_library};
use crate::files::{font, help};
use crate::proof::{Judge, Named, folders, only_path};
use crate::text::{number, text, unquoted};
use crate::{Check, Doubt, Entry, Finding, Listed, Pc, Progress, Report, Unread};

const CURRENT: &str = r"Software\Microsoft\Windows\CurrentVersion";
pub(crate) const CLASSES: &str = r"Software\Classes";
const FONTS: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Fonts";
const MUI_CACHE: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache";

/// Whether a check's entries are the values of its keys (or the keys under them).
fn of_values(check: Check) -> bool {
    matches!(
        check,
        Check::SharedDlls | Check::Fonts | Check::HelpFiles | Check::Startup | Check::MuiCache
    )
}

/// The keys whose entries `check` looks at. One that both views share is there once.
fn places(check: Check, pc: &dyn Pc) -> Vec<RegKey> {
    let user = |path: &str| RegKey::new(RegRoot::CurrentUser, path);
    let machine = |path: &str| RegKey::new(RegRoot::LocalMachine, path);
    let current = |name: &str| format!(r"{CURRENT}\{name}");
    let views = |key: RegKey| {
        let other = pc.two_views().then(|| key.clone().in_view(RegView::Bits32));
        [key].into_iter().chain(other).collect::<Vec<_>>()
    };
    let both = |name: &str| views(machine(&current(name)));
    let users_and_both = |name: &str| [vec![user(&current(name))], both(name)].concat();
    match check {
        Check::SharedDlls => both("SharedDLLs"),
        Check::FileExtensions => vec![user(CLASSES), machine(CLASSES)],
        Check::Classes => {
            let ids = format!(r"{CLASSES}\CLSID");
            [views(user(&ids)), views(machine(&ids))].concat()
        }
        // Both views share these two (Microsoft: "Registry Keys Affected by WOW64").
        Check::TypeLibraries => {
            let ids = format!(r"{CLASSES}\TypeLib");
            vec![user(&ids), machine(&ids)]
        }
        Check::Fonts => vec![user(FONTS), machine(FONTS)],
        Check::HelpFiles => [
            views(machine(r"Software\Microsoft\Windows\Help")),
            views(machine(r"Software\Microsoft\Windows\HTML Help")),
        ]
        .concat(),
        Check::Applications => users_and_both("Uninstall"),
        Check::AppPaths => vec![user(&current("App Paths")), machine(&current("App Paths"))],
        Check::Startup => users_and_both("Run"),
        Check::MuiCache => vec![user(MUI_CACHE)],
    }
}

/// Goes through the entries of `check`; `false` when `on` stopped it.
pub(crate) fn look(
    check: Check,
    pc: &dyn Pc,
    on: &mut dyn FnMut(Progress) -> bool,
    report: &mut Report,
) -> bool {
    let mut entries = Vec::new();
    for place in places(check, pc) {
        let listed = if of_values(check) {
            pc.values(&place).map(|l| take(l, &place, report))
        } else {
            pc.keys(&place).map(|l| {
                let named = |name| NamedValue {
                    name,
                    value: RegValue::sz(""),
                };
                let keys = take(l, &place, report).into_iter();
                let mine = |name: &String| check != Check::FileExtensions || is_extension(name);
                keys.filter(mine).map(named).collect()
            })
        };
        match listed {
            Ok(listed) => entries.extend(listed.into_iter().map(|e| (place.clone(), e))),
            Err(Unread) => report.unread.push(place),
        }
    }
    let of = entries.len();
    for (done, (place, NamedValue { name, value })) in entries.into_iter().enumerate() {
        if !on(Progress { check, done, of }) {
            return false;
        }
        if of_values(check) {
            report
                .findings
                .extend(judge_value(check, place, name, value, pc));
            continue;
        }
        let key = place.child(&name);
        match pc.tree(&key) {
            Ok(Some(tree)) => match judge_key(check, key.clone(), tree, pc) {
                Ok(finding) => report.findings.extend(finding),
                Err(Unread) => report.unread.push(key),
            },
            Ok(None) => {}
            Err(Unread) => report.unread.push(key),
        }
    }
    on(Progress {
        check,
        done: of,
        of,
    })
}

/// What was read of `place`; what wasn't goes to the report.
fn take<T>(listed: Listed<T>, place: &RegKey, report: &mut Report) -> Vec<T> {
    report.odd += listed.odd;
    if listed.cut {
        report.cut.push(place.clone());
    }
    listed.items
}

/// The entry of `finding` as it is now, judged: none when it is gone, an inner none when it is
/// no finding any more.
pub(crate) fn again(finding: &Finding, pc: &dyn Pc) -> Result<Option<Option<Finding>>, Unread> {
    let check = finding.check;
    match &finding.entry {
        Entry::Value { key, name, .. } => {
            let listed = pc.values(key)?;
            let now = listed.items.into_iter().find(|v| v.name == *name);
            if now.is_none() && (listed.cut || listed.odd > 0) {
                return Err(Unread);
            }
            Ok(now.map(|v| judge_value(check, key.clone(), v.name, v.value, pc)))
        }
        Entry::Key { key, .. } => match pc.tree(key)? {
            Some(tree) => judge_key(check, key.clone(), tree, pc).map(Some),
            None => Ok(None),
        },
    }
}

fn judge_value(
    check: Check,
    key: RegKey,
    name: String,
    value: RegValue,
    pc: &dyn Pc,
) -> Option<Finding> {
    let judge = judge(&key, pc);
    let (data, doubt) = match check {
        Check::SharedDlls => shared_dll(&name, &value, &judge),
        Check::Fonts => font(&value, &judge),
        Check::HelpFiles => help(&name, &value, &judge),
        Check::Startup => startup(&value, &judge),
        Check::MuiCache => mui_cache(&name, &judge),
        Check::FileExtensions
        | Check::Classes
        | Check::TypeLibraries
        | Check::Applications
        | Check::AppPaths => None,
    }?;
    Some(Finding {
        check,
        entry: Entry::Value { key, name, value },
        data,
        doubt,
    })
}

fn judge_key(
    check: Check,
    key: RegKey,
    tree: RegTree,
    pc: &dyn Pc,
) -> Result<Option<Finding>, Unread> {
    let found = match check {
        Check::FileExtensions => extension(&key, &tree, pc)?,
        Check::Classes => class(&key, &tree, &judge(&key, pc))?,
        Check::TypeLibraries => type_library(&key, &tree, &judge(&key, pc)),
        Check::Applications => application(&key, &tree, &judge(&key, pc)),
        Check::AppPaths => app_path(&tree, &judge(&key, pc)),
        Check::SharedDlls | Check::Fonts | Check::HelpFiles | Check::Startup | Check::MuiCache => {
            None
        }
    };
    Ok(found.map(|(data, doubt)| Finding {
        check,
        entry: Entry::Key { key, tree },
        data,
        doubt,
    }))
}

/// What an entry names, and what speaks against ticking it.
pub(crate) type Found = (String, Option<Doubt>);

fn judge<'a>(key: &RegKey, pc: &'a dyn Pc) -> Judge<'a> {
    let everyones = key.root != RegRoot::CurrentUser;
    // Windows keeps an account's classes on the PC (in its Local AppData), whatever roams.
    let stays_here = key.is_within(&RegKey::new(RegRoot::CurrentUser, CLASSES));
    Judge {
        pc,
        everyones,
        roams: !everyones && !stays_here && pc.roams(),
    }
}

/// The doubt about an entry that is named by a path; none at all when it isn't one to list.
fn kept_by_path(path: &str, judge: &Judge) -> Option<Option<Doubt>> {
    // Windows fills in no variable in a name.
    let more = path.contains('%').then_some(Doubt::NotUnderstood);
    let more: Vec<Doubt> = more.into_iter().collect();
    judge.decide(&[Named::path(path)], None, &more).ok()
}

/// A counter for a file: the value's name is the path, its data the count.
fn shared_dll(name: &str, value: &RegValue, judge: &Judge) -> Option<Found> {
    number(value)?;
    let doubt = kept_by_path(name, judge)?;
    Some((name.to_owned(), doubt))
}

/// The doubt about a program whose ending isn't written: Windows tries more than `.exe`.
fn without_ending(named: &Named) -> Vec<Doubt> {
    let ending = named.has_program_ending();
    (!ending)
        .then_some(Doubt::NotUnderstood)
        .into_iter()
        .collect()
}

/// A command line that Windows starts at each sign-in.
fn startup(value: &RegValue, judge: &Judge) -> Option<Found> {
    let command = text(value)?;
    if !judge.starts_nothing(&command) {
        return None;
    }
    let named = Named::data(value);
    let more = without_ending(&named);
    // For `rundll32` the library is missing, and it is there itself.
    let doubt = judge.decide(&[named], Some(Doubt::InUse), &more);
    Some((command, doubt.ok()?))
}

/// A program's name, kept by its path.
fn mui_cache(name: &str, judge: &Judge) -> Option<Found> {
    // Windows 7 writes the path alone.
    let path = [".FriendlyAppName", ".ApplicationCompany"]
        .iter()
        .find_map(|end| name.strip_suffix(end))
        .unwrap_or(name);
    let doubt = kept_by_path(path, judge)?;
    Some((path.to_owned(), doubt))
}

fn is_extension(name: &str) -> bool {
    name.len() > 1 && name.starts_with('.')
}

/// An extension that says nothing but a type, which is registered nowhere. Windows ignores such a
/// default (Microsoft: "If the ProgID is unregistered, it is ignored").
fn extension(key: &RegKey, tree: &RegTree, pc: &dyn Pc) -> Result<Option<Found>, Unread> {
    let ([only], []) = (tree.values.as_slice(), tree.subkeys.as_slice()) else {
        return Ok(None);
    };
    let Some(class) = text(&only.value).filter(|_| only.name.is_empty()) else {
        return Ok(None);
    };
    if class.contains('\\') {
        return Ok(None);
    }
    let Some((_, ext)) = key.path.rsplit_once('\\') else {
        return Ok(None);
    };
    for root in [RegRoot::CurrentUser, RegRoot::LocalMachine] {
        let classes = RegKey::new(root, CLASSES);
        if pc.key_exists(&classes.child(&class))?
            || (root != key.root && pc.key_exists(&classes.child(ext))?)
        {
            return Ok(None);
        }
    }
    Ok(Some((format!("{ext} ({class})"), Some(Doubt::Harmless))))
}

/// The value `name` of a key, in any case.
pub(crate) fn value_of<'a>(tree: &'a RegTree, name: &str) -> Option<&'a RegValue> {
    let mut all = tree.values.iter();
    all.find(|v| v.name.eq_ignore_ascii_case(name))
        .map(|v| &v.value)
}

/// An uninstall entry with nothing left to uninstall: its uninstaller, that one's folder and
/// everything else it names are gone.
fn application(key: &RegKey, tree: &RegTree, judge: &Judge) -> Option<Found> {
    let value = |name: &str| value_of(tree, name);
    let on = |name: &str| value(name).is_some_and(|v| number(v) != Some(0));
    // Parts of Windows or of another program, updates, and what Windows Installer keeps itself.
    let not_judged = on("SystemComponent")
        || on("WindowsInstaller")
        || ["ParentKeyName", "ParentDisplayName", "ReleaseType"]
            .iter()
            .any(|n| value(n).is_some())
        || is_guid(key.path.rsplit('\\').next().unwrap_or_default());
    if not_judged {
        return None;
    }
    let shown = text(value("DisplayName")?)?;
    let uninstaller = value("UninstallString")?;
    if !judge.starts_nothing(&text(uninstaller)?) {
        return None;
    }
    let mut named: Vec<Named> = tree.values.iter().map(Named::value).collect();
    let located = value("InstallLocation").is_some_and(|v| !Named::data(v).paths.is_empty());
    let folders = folders(&Named::data(uninstaller).paths, judge.pc);
    if !located && folders.as_ref().is_none_or(Vec::is_empty) {
        return None;
    }
    named.extend(folders.iter().flatten().map(|f| Named::path(f)));
    let mut more = Vec::new();
    if !located {
        // An installer may keep its uninstaller far from the program.
        more.push(Doubt::NoFolder);
    }
    if !tree.subkeys.is_empty() {
        more.push(Doubt::InUse);
    }
    Some((shown, judge.decide(&named, None, &more).ok()?))
}

/// A GUID in braces and nothing else: a class, or a product of Windows Installer.
pub(crate) fn is_guid(name: &str) -> bool {
    let inner = name.strip_prefix('{').and_then(|n| n.strip_suffix('}'));
    inner.is_some_and(|n| {
        n.len() == 36
            && n.char_indices().all(|(i, c)| match i {
                8 | 13 | 18 | 23 => c == '-',
                _ => c.is_ascii_hexdigit(),
            })
    })
}

/// A program's name that Windows leads to a file.
fn app_path(tree: &RegTree, judge: &Judge) -> Option<Found> {
    // Without one the entry only adds folders to the search path.
    let written = value_of(tree, "")?;
    let path = text(written)?;
    let path = unquoted(&path);
    let own = Named::data(written);
    // Windows adds the ending where it isn't written.
    let mut asked = own.paths.iter().map(String::as_str).chain([path]);
    if !asked.all(|p| judge.missing(p) && judge.missing(&format!("{p}.exe"))) {
        return None;
    }
    let mut more = without_ending(&own);
    if only_path(path).is_none() {
        more.push(Doubt::NotUnderstood);
    }
    if !tree.subkeys.is_empty() {
        more.push(Doubt::InUse);
    }
    // The folder it adds to the search path can still be used.
    let named: Vec<Named> = tree.values.iter().map(Named::value).collect();
    let doubt = judge.decide(&named, Some(Doubt::InUse), &more).ok()?;
    Some((path.to_owned(), doubt))
}
