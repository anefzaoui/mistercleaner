//! Internet Explorer's add-ons, on Windows 7 to 8.1: what programs registered for it.
//!
//! - Browser Helper Objects and toolbars, by class id: the class names them and their file;
//! - buttons and menu items (`Extensions`), with a text of their own;
//! - off by its own record (`Ext\Settings\<class id>`: `Flags` with bit 0 or 4, and `Version`
//!   `*`), or by a policy (`Policies\Ext\CLSID`: 0 off, 1 on, 2 left to the person).

use std::path::PathBuf;

use crate::{Browser, By, Extension, Family, Hive, Icon, MOST_EXTENSIONS, Pc};

const HELPERS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\Browser Helper Objects";
const TOOLBARS: &str = r"SOFTWARE\Microsoft\Internet Explorer\Toolbar";
const BUTTONS: &str = r"SOFTWARE\Microsoft\Internet Explorer\Extensions";
const SETTINGS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Ext\Settings";
const POLICY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Ext\CLSID";
const CLASSES: &str = r"SOFTWARE\Classes\CLSID";

const MACHINES: [Hive; 2] = [Hive::Machine, Hive::Machine32];

/// `{01234567-89AB-CDEF-0123-456789ABCDEF}`: never a path.
fn is_class(s: &str) -> bool {
    s.len() == 38
        && s.starts_with('{')
        && s.ends_with('}')
        && s[1..37].chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

pub fn read(pc: &dyn Pc) -> Browser {
    let mut out = Browser {
        name: "Internet Explorer".into(),
        heading: "Internet Explorer".into(),
        family: Family::InternetExplorer,
        folder: PathBuf::new(),
        profiles: 1,
        extensions: Vec::new(),
        unread: Vec::new(),
        cut: false,
    };
    let mut seen: Vec<(Hive, String)> = Vec::new();
    let mut add = |hive: Hive, class: String, button: Option<String>| {
        let known = (hive, class.to_uppercase());
        if !is_class(&class) || seen.contains(&known) {
            return;
        }
        if out.extensions.len() == MOST_EXTENSIONS {
            out.cut = true;
            return;
        }
        seen.push(known);
        out.extensions.push(add_on(pc, hive, class, button));
    };
    for hive in MACHINES {
        for class in pc.keys(hive, HELPERS) {
            add(hive, class, None);
        }
        for class in pc.values(hive, TOOLBARS) {
            add(hive, class, None);
        }
    }
    for hive in [Hive::Account, Hive::Machine, Hive::Machine32] {
        for id in pc.keys(hive, BUTTONS) {
            let key = format!(r"{BUTTONS}\{id}");
            // `@file,-7` names a text inside a file, which isn't opened for it.
            let own = |v: &str| {
                pc.text(hive, &key, v)
                    .filter(|t| !t.trim().is_empty() && !t.starts_with('@'))
            };
            let name = own("ButtonText")
                .or_else(|| own("MenuText").map(|t| t.replace('&', "")))
                .unwrap_or_default();
            add(hive, id, Some(name));
        }
    }
    out
}

fn add_on(pc: &dyn Pc, hive: Hive, class: String, button: Option<String>) -> Extension {
    // A button may name another class that does its work, or a program.
    let key = format!(r"{BUTTONS}\{class}");
    let works = button
        .as_ref()
        .and_then(|_| pc.text(hive, &key, "ClsidExtension"))
        .filter(|c| is_class(c))
        .unwrap_or_else(|| class.clone());
    let of_class = |sub: &str| {
        let key = format!(r"{CLASSES}\{works}{sub}");
        [Hive::Account, hive]
            .into_iter()
            .find_map(|h| pc.text(h, &key, ""))
            .filter(|t| !t.trim().is_empty())
    };
    let file = of_class(r"\InprocServer32")
        .or_else(|| button.as_ref().and_then(|_| pc.text(hive, &key, "Exec")))
        .map(|f| PathBuf::from(pc.expand(f.trim().trim_matches('"'))));
    let (on, off, by) = on(pc, &class);
    Extension {
        name: button
            .filter(|b| !b.is_empty())
            .or_else(|| of_class(""))
            .unwrap_or_else(|| class.clone()),
        version: None,
        publisher: file.as_ref().and_then(|f| pc.company(f)),
        on: Some(on),
        off,
        by,
        profile: String::new(),
        profile_folder: PathBuf::new(),
        icon: file.clone().map_or(Icon::None, Icon::Program),
        file,
        id: match hive {
            Hive::Machine32 => format!("{class} (32-bit)"),
            _ => class,
        },
    }
}

/// Whether Internet Explorer loads `class`, why not, and who decided.
fn on(pc: &dyn Pc, class: &str) -> (bool, Option<&'static str>, By) {
    let policy = [Hive::Machine, Hive::Account]
        .into_iter()
        .find_map(|h| pc.text(h, POLICY, class));
    match policy.as_deref().map(str::trim) {
        Some("0") => return (false, Some("a policy switched it off"), By::Policy),
        Some("1") => return (true, None, By::Policy),
        _ => {}
    }
    let key = format!(r"{SETTINGS}\{class}");
    let flags = pc.number(Hive::Account, &key, "Flags").unwrap_or(0);
    let every = pc.text(Hive::Account, &key, "Version").as_deref() == Some("*");
    if flags & 0x11 != 0 && every {
        return (false, Some("switched off in the browser"), By::Program);
    }
    (true, None, By::Program)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakePc;

    const HELPER: &str = "{11111111-1111-1111-1111-111111111111}";
    const BUTTON: &str = "{22222222-2222-2222-2222-222222222222}";

    fn pc() -> FakePc {
        let class = format!(r"{CLASSES}\{HELPER}");
        FakePc::new()
            .key(Hive::Machine, &format!(r"{HELPERS}\{HELPER}"))
            .key(Hive::Machine, &format!(r"{HELPERS}\..\oops"))
            .text(Hive::Machine, &class, "", "Example Helper")
            .text(
                Hive::Machine,
                &format!(r"{class}\InprocServer32"),
                "",
                r"C:\Ex\helper.dll",
            )
            .text(Hive::Machine, TOOLBARS, HELPER, "")
            .text(
                Hive::Account,
                &format!(r"{BUTTONS}\{BUTTON}"),
                "MenuText",
                "Send to &Example",
            )
            .company(r"C:\Ex\helper.dll", "Example Ltd")
    }

    #[test]
    fn helpers_toolbars_and_buttons_are_listed_once() {
        let b = read(&pc());
        let names: Vec<&str> = b.extensions.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Example Helper", "Send to Example"]);
        let e = &b.extensions[0];
        assert_eq!(e.publisher.as_deref(), Some("Example Ltd"));
        assert_eq!(e.icon, Icon::Program(r"C:\Ex\helper.dll".into()));
        assert_eq!((e.on, e.by), (Some(true), By::Program));
    }

    #[test]
    fn off_by_its_own_record_or_a_policy() {
        let key = format!(r"{SETTINGS}\{HELPER}");
        let first = |pc: FakePc| {
            let e = read(&pc).extensions.remove(0);
            (e.on, e.by)
        };
        let half = || pc().number(Hive::Account, &key, "Flags", 1);
        assert_eq!(first(half()), (Some(true), By::Program), "no version");
        let whole = half().text(Hive::Account, &key, "Version", "*");
        assert_eq!(first(whole), (Some(false), By::Program));
        let policy = |v| pc().text(Hive::Machine, POLICY, HELPER, v);
        assert_eq!(first(policy("0")), (Some(false), By::Policy));
        assert_eq!(first(policy("1")), (Some(true), By::Policy));
        assert_eq!(first(policy("2")), (Some(true), By::Program));
    }
}
