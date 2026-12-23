//! The rule of each check: where it looks, and when an entry there leads nowhere.

use mcl_changes::{NamedValue, RegKey, RegRoot, RegTree, RegValue, RegView};

use crate::text::{
    folder_of, icon_file, low, may_mean_another, number, program_path, text, unquoted, within,
};
use crate::{Check, Doubt, Entry, Finding, Listed, Pc, Progress, Report, There, Unread};

const CURRENT: &str = r"Software\Microsoft\Windows\CurrentVersion";
const CLASSES: &str = r"Software\Classes";
const MUI_CACHE: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache";

/// Whether a check's entries are the values of its keys (or the keys under them).
fn of_values(check: Check) -> bool {
    matches!(check, Check::SharedDlls | Check::Startup | Check::MuiCache)
}

/// The keys whose entries `check` looks at. One that both views share is there once.
fn places(check: Check, pc: &dyn Pc) -> Vec<RegKey> {
    let user = |path: &str| RegKey::new(RegRoot::CurrentUser, path);
    let machine = |path: &str| RegKey::new(RegRoot::LocalMachine, path);
    let current = |name: &str| format!(r"{CURRENT}\{name}");
    let both = |name: &str| {
        let key = machine(&current(name));
        let other = pc.two_views().then(|| key.clone().in_view(RegView::Bits32));
        [key].into_iter().chain(other).collect::<Vec<_>>()
    };
    let users_and_both = |name: &str| [vec![user(&current(name))], both(name)].concat();
    match check {
        Check::SharedDlls => both("SharedDLLs"),
        Check::FileExtensions => vec![user(CLASSES), machine(CLASSES)],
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
    let (data, doubt) = match check {
        Check::SharedDlls => shared_dll(&name, &value, pc),
        Check::Startup => startup(&value, pc),
        Check::MuiCache => mui_cache(&name, pc),
        Check::FileExtensions | Check::Applications | Check::AppPaths => None,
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
        Check::Applications => application(&key, &tree, pc),
        Check::AppPaths => app_path(&tree, pc),
        Check::SharedDlls | Check::Startup | Check::MuiCache => None,
    };
    Ok(found.map(|(data, doubt)| Finding {
        check,
        entry: Entry::Key { key, tree },
        data,
        doubt,
    }))
}

/// What an entry names, and what speaks against ticking it.
type Found = (String, Option<Doubt>);

/// A counter for a file: the value's name is the path, its data the count.
fn shared_dll(name: &str, value: &RegValue, pc: &dyn Pc) -> Option<Found> {
    number(value)?;
    missing(name, pc).then(|| (name.to_owned(), doubt(name, pc)))
}

/// A command line that Windows starts at each sign-in.
fn startup(value: &RegValue, pc: &dyn Pc) -> Option<Found> {
    let command = text(value)?;
    let gone = all_missing(&command, pc, |c| pc.program(c));
    gone.then(|| {
        let path = program_path(&command).unwrap_or(&command);
        (command.clone(), doubt(path, pc))
    })
}

/// A program's name, kept by its path.
fn mui_cache(name: &str, pc: &dyn Pc) -> Option<Found> {
    // Windows 7 writes the path alone.
    let path = [".FriendlyAppName", ".ApplicationCompany"]
        .iter()
        .find_map(|end| name.strip_suffix(end))
        .unwrap_or(name);
    missing(path, pc).then(|| (path.to_owned(), doubt(path, pc)))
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

/// An uninstall entry with nothing left to uninstall: its uninstaller, its folder and every other
/// file it names are gone.
fn application(key: &RegKey, tree: &RegTree, pc: &dyn Pc) -> Option<Found> {
    let value = |name: &str| {
        let mut all = tree.values.iter();
        all.find(|v| v.name.eq_ignore_ascii_case(name))
            .map(|v| &v.value)
    };
    // One that is there and isn't text can't be judged: the whole entry is left then.
    let words = |name: &str| match value(name) {
        None => Some(None),
        Some(v) if v.data.iter().all(|b| *b == 0) => Some(None),
        Some(v) => text(v).map(Some),
    };
    let on = |name: &str| value(name).is_some_and(|v| number(v) != Some(0));
    // Parts of Windows or of another program, updates, and what Windows Installer keeps itself.
    let not_judged = on("SystemComponent")
        || on("WindowsInstaller")
        || ["ParentKeyName", "ParentDisplayName", "ReleaseType"]
            .iter()
            .any(|n| value(n).is_some())
        || is_product_code(key.path.rsplit('\\').next().unwrap_or_default());
    if not_judged {
        return None;
    }
    let shown = words("DisplayName")??;
    let uninstaller = words("UninstallString")??;
    if !all_missing(&uninstaller, pc, |c| pc.program(c)) {
        return None;
    }
    let path = pc.expand(&uninstaller);
    let path = program_path(&path)?;
    let folder = match words("InstallLocation")? {
        Some(folder) => unquoted(&folder).to_owned(),
        None => folder_of(path)?.to_owned(),
    };
    if !missing(&folder, pc) {
        return None;
    }
    if let Some(icon) = words("DisplayIcon")?
        && !missing(icon_file(&icon), pc)
    {
        return None;
    }
    for command in ["QuietUninstallString", "ModifyPath"] {
        if let Some(command) = words(command)?
            && !all_missing(&command, pc, |c| pc.program(c))
        {
            return None;
        }
    }
    let part = (!tree.subkeys.is_empty()).then_some(Doubt::InUse);
    let doubt = doubt(path, pc).or_else(|| doubt(&folder, pc)).or(part);
    Some((shown, doubt))
}

/// A product code of Windows Installer: a GUID in braces and nothing else.
fn is_product_code(name: &str) -> bool {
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
fn app_path(tree: &RegTree, pc: &dyn Pc) -> Option<Found> {
    let value = |name: &str| {
        let mut all = tree.values.iter();
        all.find(|v| v.name.eq_ignore_ascii_case(name))
            .map(|v| &v.value)
    };
    // Without one the entry only adds folders to the search path.
    let path = text(value("")?)?;
    let path = unquoted(&path);
    // Windows adds the ending where it isn't written.
    if !missing(path, pc) || !missing(&format!("{path}.exe"), pc) {
        return None;
    }
    let folders = value("Path").is_some_and(|v| match text(v) {
        Some(list) => list
            .split(';')
            .map(unquoted)
            .any(|dir| !dir.is_empty() && !missing(dir, pc)),
        None => v.data.iter().any(|b| *b != 0),
    });
    let part = folders || !tree.subkeys.is_empty() || value("DropTarget").is_some();
    let doubt = doubt(path, pc).or(part.then_some(Doubt::InUse));
    Some((path.to_owned(), doubt))
}

/// Whether nothing is at `path`, whatever folder its text can mean.
fn missing(path: &str, pc: &dyn Pc) -> bool {
    all_missing(path, pc, |p| pc.at(p))
}

/// Whether `ask` says missing to every spelling of `written`, a path or a command line. Text with
/// a variable nobody knows isn't judged.
fn all_missing(written: &str, pc: &dyn Pc, ask: impl Fn(&str) -> There) -> bool {
    let mut spellings = vec![written.to_owned()];
    if pc.two_views() {
        // A 32-bit program means its own folders by these names.
        for name in ["ProgramFiles", "CommonProgramFiles"] {
            if let Some(other) = replaced(written, &format!("%{name}%"), &format!("%{name}(x86)%"))
            {
                spellings.push(other);
            }
        }
    }
    let mut spellings: Vec<String> = spellings.iter().map(|s| pc.expand(s)).collect();
    if spellings.iter().any(|s| s.matches('%').count() > 1) {
        return false;
    }
    if pc.two_views()
        && let Some(windows) = pc.windows()
    {
        let windows = windows.trim_end_matches('\\');
        let system = |name: &str| format!(r"{windows}\{name}\");
        let other: Vec<String> = spellings
            .iter()
            .filter_map(|s| replaced(s, &system("System32"), &system("SysWOW64")))
            .collect();
        spellings.extend(other);
    }
    spellings.iter().all(|s| ask(s) == There::Missing)
}

/// `s` with every `from` in it, in any case and with `/` or `\`, as `to`; none when it has none.
fn replaced(s: &str, from: &str, to: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = s;
    let same = |a: char, b: char| {
        a == b || (matches!(a, '/' | '\\') && b == '\\') || a.to_lowercase().eq(b.to_lowercase())
    };
    let mut any = false;
    while let Some(c) = rest.chars().next() {
        let mut here = rest.chars();
        if from
            .chars()
            .all(|f| here.next().is_some_and(|c| same(c, f)))
        {
            out.push_str(to);
            rest = here.as_str();
            any = true;
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    any.then_some(out)
}

/// What speaks against ticking an entry that names `path`, or a command that starts with one.
fn doubt(path: &str, pc: &dyn Pc) -> Option<Doubt> {
    let Some(windows) = pc.windows() else {
        return Some(Doubt::Windows);
    };
    let (path, windows) = (low(&pc.expand(path)), low(&windows));
    let program = program_path(&path).unwrap_or(&path);
    if may_mean_another(program) {
        return Some(Doubt::OddPath);
    }
    if path.get(..2) != windows.get(..2) {
        return Some(Doubt::OtherDrive);
    }
    let own = [
        r"\program files\windowsapps",
        r"\program files\common files\microsoft shared",
        r"\program files (x86)\common files\microsoft shared",
    ];
    let of_windows = within(&path, &windows)
        || own
            .iter()
            .any(|dir| path.get(2..).is_some_and(|p| within(p, dir)));
    of_windows.then_some(Doubt::Windows)
}
