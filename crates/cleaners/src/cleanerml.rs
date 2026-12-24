//! BleachBit's CleanerML: one `<cleaner>` (an application) of `<option>`s (items), each a list of
//! `<action>`s. Only what applies on Windows is kept.
//!
//! The format is BleachBit's (`doc/cleaner_markup_language.xsd` upstream). What each `search`
//! takes, as BleachBit's own code does it:
//! `file` the path itself; `glob` the paths matching it; `walk.files` every file below it;
//! `walk.all` every file and folder below it; `walk.top` the same and the folder itself; `deep`
//! a search below it, filtered by its regular expressions.

use std::collections::HashMap;

use crate::kinds::ItemKind;
use crate::model::{EntryKind, FileRule, FolderPolicy, Item, RegexFilter, Rule, WindowsRange};
use crate::pattern::Dialect;
use crate::registry::RegKey;
use crate::sources::Source;

/// What a file gave, and what it left out (for the counts tests and reviewers read).
#[derive(Debug, Default)]
pub struct Parsed {
    pub items: Vec<Item>,
    /// Actions dropped: for another system, or needing a variable read from the registry.
    pub skipped_actions: usize,
}

fn for_windows(node: roxmltree::Node) -> bool {
    node.attribute("os")
        .is_none_or(|os| os.eq_ignore_ascii_case("windows"))
}

/// Paths that can only be another system's, whatever their `os` says.
fn unix_only(path: &str) -> bool {
    path.starts_with('/')
        || ["$XDG_", "${XDG_", "$HOME", "${HOME", "$LOGNAME", "$USER/"]
            .iter()
            .any(|v| path.contains(v))
}

pub fn parse(source: Source, file: &'static str, text: &str) -> Result<Parsed, String> {
    let doc = roxmltree::Document::parse(text).map_err(|e| format!("{file}: {e}"))?;
    let root = doc.root_element();
    if root.tag_name().name() != "cleaner" {
        return Err(format!("{file}: the root is not <cleaner>"));
    }
    let mut out = Parsed::default();
    if !for_windows(root) {
        return Ok(out);
    }
    let cleaner_id = root
        .attribute("id")
        .ok_or_else(|| format!("{file}: <cleaner> has no id"))?;
    let child_text = |node: roxmltree::Node, tag: &str| {
        node.children()
            .find(|c| c.has_tag_name(tag))
            .and_then(|c| c.text())
            .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
    };
    let application =
        child_text(root, "label").ok_or_else(|| format!("{file}: <cleaner> has no label"))?;

    // `$$name$$` variables: their Windows values; `None` when one is read from the registry
    // (not supported yet, so the actions using it are skipped).
    let mut vars: HashMap<String, Option<Vec<String>>> = HashMap::new();
    for var in root.children().filter(|c| c.has_tag_name("var")) {
        let Some(name) = var.attribute("name") else {
            continue;
        };
        let entry = vars
            .entry(name.to_lowercase())
            .or_insert_with(|| Some(Vec::new()));
        for value in var.children().filter(|c| c.has_tag_name("value")) {
            if !for_windows(value) {
                continue;
            }
            if value.attribute("search") == Some("winreg") {
                *entry = None;
            } else if let (Some(values), Some(t)) = (entry.as_mut(), value.text()) {
                values.push(t.trim().to_string());
            }
        }
    }

    // A name without an ending is another system's (`skype`): Windows' programs have one.
    let mut close_first: Vec<String> = Vec::new();
    for running in root.children().filter(|c| c.has_tag_name("running")) {
        let name = running.text().map(str::trim).unwrap_or_default();
        if running.attribute("type") == Some("exe")
            && for_windows(running)
            && name.contains('.')
            && !close_first.iter().any(|n| n.eq_ignore_ascii_case(name))
        {
            close_first.push(name.to_string());
        }
    }

    for option in root.children().filter(|c| c.has_tag_name("option")) {
        let Some(option_id) = option.attribute("id") else {
            continue;
        };
        if !for_windows(option) {
            continue;
        }
        let mut rules = Vec::new();
        for action in option.children().filter(|c| c.has_tag_name("action")) {
            if !for_windows(action) {
                out.skipped_actions += 1;
                continue;
            }
            match action_rules(action, &vars) {
                Some(mut r) if !r.is_empty() => rules.append(&mut r),
                _ => out.skipped_actions += 1,
            }
        }
        if rules.is_empty() {
            continue;
        }
        let warning = child_text(option, "warning");
        out.items.push(Item {
            id: format!("{}/{cleaner_id}/{option_id}", source.id()),
            source,
            file,
            application: application.clone(),
            name: child_text(option, "label").unwrap_or_else(|| option_id.to_string()),
            description: child_text(option, "description"),
            kind: ItemKind::from_warning(&warning),
            unread: true,
            warning,
            min_age: None,
            only_dead_shortcuts: false,
            close_first: close_first.clone(),
            default_on: false,
            windows: WindowsRange::default(),
            detect: Vec::new(),
            rules,
            lines: Vec::new(),
            excludes: Vec::new(),
        });
    }
    Ok(out)
}

/// One action's rules, one per value of the `$$variables$$` in its path; `None` when it can't
/// apply on Windows.
fn action_rules(
    action: roxmltree::Node,
    vars: &HashMap<String, Option<Vec<String>>>,
) -> Option<Vec<Rule>> {
    let command = action.attribute("command")?;
    if command == "winreg" {
        let key = RegKey::parse(action.attribute("path")?)?;
        let value = action.attribute("name").map(str::to_string);
        return Some(vec![Rule::Registry { key, value }]);
    }
    // Commands with nothing to find on disk.
    if matches!(
        command,
        "process" | "process.terminate" | "win.shell.change.notify"
    ) {
        return None;
    }
    let paths = substitute(action.attribute("path")?, vars)?;
    let paths: Vec<String> = paths
        .into_iter()
        .map(|p| home(&p))
        .filter(|p| !unix_only(p))
        .collect();
    if paths.is_empty() {
        return None;
    }
    let search = action.attribute("search").unwrap_or("file");
    let filter = RegexFilter {
        regex: action.attribute("regex").map(str::to_string),
        nregex: action.attribute("nregex").map(str::to_string),
        wholeregex: action.attribute("wholeregex").map(str::to_string),
        nwholeregex: action.attribute("nwholeregex").map(str::to_string),
    };
    let only = match action.attribute("type") {
        Some("f") => Some(EntryKind::File),
        Some("d") => Some(EntryKind::Folder),
        _ => None,
    };
    let truncate = match command {
        "delete" | "shred" => false,
        "truncate" => true,
        // Everything else edits inside a file (or a database), keeping the rest of it.
        _ => {
            let details: Vec<String> = action
                .attributes()
                .filter(|a| !matches!(a.name(), "command" | "path" | "search" | "os"))
                .map(|a| format!("{}={}", a.name(), a.value()))
                .collect();
            return Some(
                paths
                    .into_iter()
                    .map(|path| Rule::InFile {
                        command: command.to_string(),
                        path,
                        details: details.join(" "),
                    })
                    .collect(),
            );
        }
    };
    paths
        .into_iter()
        .map(|path| {
            let (folder, names, recurse, folders) = match search {
                "file" | "glob" => {
                    let (folder, name) = split_last(&path)?;
                    (folder, vec![name], false, FolderPolicy::Matching)
                }
                "walk.files" | "deep" => (path, Vec::new(), true, FolderPolicy::Keep),
                "walk.all" => (path, Vec::new(), true, FolderPolicy::Subfolders),
                "walk.top" => (path, Vec::new(), true, FolderPolicy::SubfoldersAndSelf),
                _ => return None,
            };
            Some(Rule::Files(FileRule {
                folder,
                names,
                recurse,
                folders,
                only,
                filter: filter.clone(),
                truncate,
                dialect: Dialect::CleanerMl,
            }))
        })
        .collect()
}

/// `~` is the account's folder on Windows too (BleachBit expands it so): `~/.python_history`.
fn home(path: &str) -> String {
    match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            format!("%UserProfile%{rest}")
        }
        _ => path.to_string(),
    }
}

/// `C:\a\b\name` into (`C:\a\b`, `name`); a trailing separator is not a name.
fn split_last(path: &str) -> Option<(String, String)> {
    let trimmed = path.trim_end_matches(['\\', '/']);
    let at = trimmed.rfind(['\\', '/'])?;
    let name = &trimmed[at + 1..];
    if name.is_empty() {
        return None;
    }
    Some((trimmed[..at].to_string(), name.to_string()))
}

/// Replaces each `$$name$$` with each of its values; `None` when one is unknown or has no
/// Windows value.
fn substitute(path: &str, vars: &HashMap<String, Option<Vec<String>>>) -> Option<Vec<String>> {
    let Some(start) = path.find("$$") else {
        return Some(vec![path.to_string()]);
    };
    let after = &path[start + 2..];
    let end = after.find("$$")?;
    let values = vars.get(&after[..end].to_lowercase())?.as_ref()?;
    if values.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    for v in values {
        let next = format!("{}{}{}", &path[..start], v, &after[end + 2..]);
        out.extend(substitute(&next, vars)?);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<cleaner id="demo">
  <label>Demo Browser</label>
  <var name="profile">
    <value os="windows">%LocalAppData%\Demo\Default</value>
    <value search="glob" os="windows">%LocalAppData%\Demo\Profile *</value>
    <value os="linux">$XDG_CONFIG_HOME/demo/Default</value>
  </var>
  <option id="cache">
    <label>Cache</label>
    <description>Delete the  web
      cache</description>
    <action command="delete" search="walk.all" path="$$profile$$\Cache\"/>
    <action command="delete" search="walk.all" path="$XDG_CACHE_HOME/demo/" os="linux"/>
    <action command="delete" search="glob" path="$$profile$$\*.tmp"/>
  </option>
  <option id="history">
    <label>History</label>
    <description>History</description>
    <action command="chrome.history" search="file" path="$$profile$$/History"/>
    <action command="winreg" path="HKCU\Software\Demo" name="LastUrl"/>
  </option>
  <option id="linux_only">
    <label>Linux</label>
    <description>Only there</description>
    <action command="delete" search="file" path="$XDG_DATA_HOME/demo_history"/>
  </option>
  <option id="home">
    <label>Home</label>
    <description>In the account's folder</description>
    <action command="delete" search="file" path="~/.demo_history"/>
  </option>
</cleaner>"#;

    #[test]
    fn reads_windows_actions_only() {
        let p = parse(Source::BleachBit, "bleachbit/demo.xml", SAMPLE).unwrap();
        let ids: Vec<&str> = p.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "bleachbit/demo/cache",
                "bleachbit/demo/history",
                "bleachbit/demo/home"
            ]
        );
        let cache = &p.items[0];
        assert_eq!(cache.application, "Demo Browser");
        assert_eq!(cache.description.as_deref(), Some("Delete the web cache"));
        // Two actions times two profile values.
        assert_eq!(cache.rules.len(), 4);
        let Rule::Files(r) = &cache.rules[3] else {
            panic!("a file rule")
        };
        assert_eq!(r.folder, r"%LocalAppData%\Demo\Profile *");
        assert_eq!(r.names, ["*.tmp"]);
        assert!(!r.recurse);
        let history = &p.items[1];
        assert!(
            matches!(&history.rules[0], Rule::InFile { command, .. } if command == "chrome.history")
        );
        assert!(
            matches!(&history.rules[2], Rule::Registry { value: Some(v), .. } if v == "LastUrl")
        );
        // The Linux action and the `$XDG_DATA_HOME` one.
        assert_eq!(p.skipped_actions, 2);
        let Rule::Files(r) = &p.items[2].rules[0] else {
            panic!("a file rule")
        };
        assert_eq!(r.folder, "%UserProfile%");
    }

    /// The programs to close first: those of Windows, once each, for every item of the cleaner.
    #[test]
    fn reads_the_programs_to_close_first() {
        let text = SAMPLE.replace(
            r#"<var name="profile">"#,
            r#"<running type="exe" os="windows" same_user="true">demo.exe</running>
  <running type="exe" os="windows">Demo.exe</running>
  <running type="exe" same_user="true">demo helper.exe</running>
  <running type="exe" same_user="true">demo</running>
  <running type="exe" os="linux">demo-bin.exe</running>
  <running type="pathname">~/.demo/*/lock</running>
  <var name="profile">"#,
        );
        let p = parse(Source::BleachBit, "bleachbit/demo.xml", &text).unwrap();
        assert_eq!(p.items.len(), 3);
        for item in &p.items {
            assert_eq!(
                item.close_first,
                ["demo.exe", "demo helper.exe"],
                "{}",
                item.id
            );
        }
    }

    #[test]
    fn another_systems_cleaner_gives_nothing() {
        let p = parse(
            Source::BleachBit,
            "x.xml",
            r#"<cleaner id="x" os="linux"><label>X</label></cleaner>"#,
        )
        .unwrap();
        assert!(p.items.is_empty());
    }
}
