//! One registry key, one spelling. Windows gives many names to one key: `HKCU\…` is
//! `HKU\<SID>\…`, `HKCU\Software\Classes` is `HKU\<SID>_Classes`, the 32-bit view of
//! `HKLM\SOFTWARE\X` is `HKLM\SOFTWARE\WOW6432Node\X` (while the 32-bit view of a shared key is
//! the key itself), `HKLM\SYSTEM\CurrentControlSet` is one of the `ControlSet###`. The engine
//! compares keys (its own keys, the person's exclusions, two changes of one batch) in the one
//! form [`Hives::canon`] gives: the native (64-bit) path below `HKLM` or `HKU`, lower case.
//!
//! `HKEY_CLASSES_ROOT` and `HKEY_CURRENT_CONFIG` are views merged or linked from other keys: a
//! write through them can land in `HKLM` or `HKCU` depending on what exists. A change names the
//! key itself (`HKLM\SOFTWARE\Classes\…` or `HKCU\Software\Classes\…`); the engine refuses the
//! views.
//!
//! What WOW64 shares and redirects is Microsoft's table "Registry Keys Affected by WOW64"
//! (Windows 7 and later), written here as data.

use crate::model::{RegKey, RegRoot, RegView};

/// Keys under `HKLM\SOFTWARE` that the 32-bit view shares with the 64-bit one (Windows 7 and
/// later), lower case; their subkeys too.
const SHARED_HKLM_SOFTWARE: &[&str] = &[
    r"classes",
    r"clients",
    r"microsoft\com3",
    r"microsoft\cryptography\calais\current",
    r"microsoft\cryptography\calais\readers",
    r"microsoft\cryptography\services",
    r"microsoft\ctf\systemshared",
    r"microsoft\ctf\tip",
    r"microsoft\dfs",
    r"microsoft\driver signing",
    r"microsoft\enterprisecertificates",
    r"microsoft\eventsystem",
    r"microsoft\msmq",
    r"microsoft\non-driver signing",
    r"microsoft\notepad\defaultfonts",
    r"microsoft\ole",
    r"microsoft\ras",
    r"microsoft\rpc",
    r"microsoft\software\microsoft\shared tools\msinfo",
    r"microsoft\systemcertificates",
    r"microsoft\termservlicensing",
    r"microsoft\transactionserver",
    r"microsoft\windows\currentversion\app paths",
    r"microsoft\windows\currentversion\control panel\cursors\schemes",
    r"microsoft\windows\currentversion\explorer\autoplayhandlers",
    r"microsoft\windows\currentversion\explorer\driveicons",
    r"microsoft\windows\currentversion\explorer\kindmap",
    r"microsoft\windows\currentversion\group policy",
    r"microsoft\windows\currentversion\policies",
    r"microsoft\windows\currentversion\previewhandlers",
    r"microsoft\windows\currentversion\setup",
    r"microsoft\windows\currentversion\telephony\locations",
    r"microsoft\windows nt\currentversion\console",
    r"microsoft\windows nt\currentversion\fontdpi",
    r"microsoft\windows nt\currentversion\fontlink",
    r"microsoft\windows nt\currentversion\fontmapper",
    r"microsoft\windows nt\currentversion\fonts",
    r"microsoft\windows nt\currentversion\fontsubstitutes",
    r"microsoft\windows nt\currentversion\gre_initialize",
    r"microsoft\windows nt\currentversion\image file execution options",
    r"microsoft\windows nt\currentversion\language pack",
    r"microsoft\windows nt\currentversion\networkcards",
    r"microsoft\windows nt\currentversion\perflib",
    r"microsoft\windows nt\currentversion\ports",
    r"microsoft\windows nt\currentversion\print",
    r"microsoft\windows nt\currentversion\profilelist",
    r"microsoft\windows nt\currentversion\time zones",
    r"policies",
    r"registeredapplications",
];

/// Subkeys of a Classes key (`HKLM\SOFTWARE\Classes`, `HKU\<SID>_Classes`) that the 32-bit view
/// redirects to its `WOW6432Node`; the rest of Classes is shared.
const REDIRECTED_CLASSES: &[&str] = &[
    "clsid",
    "directshow",
    "interface",
    "media type",
    "mediafoundation",
];

/// Subkeys of `HKLM\SOFTWARE\Classes\WOW6432Node` that are links back to the shared key.
const CLASSES_WOW_LINKS: &[&str] = &["appid", "protocols", "typelib"];

/// Where a trunk is: below a Classes key (the machine's or the account's), a `Software` key
/// (the machine's or the account's), the rest of an account's hive, a control set, or the rest
/// of `HKLM\SYSTEM`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Base {
    Classes,
    Software,
    User,
    ControlSet,
    System,
}

/// The keys of trunk rank below each base, lower case, without `WOW6432Node`: removing one
/// whole would take every program's entries with it (class ids, interfaces, startup and
/// uninstall entries, services, device classes).
const TRUNKS: &[(Base, &[&str])] = &[
    (
        Base::Classes,
        &[
            "*",
            r"*\shell",
            r"*\shellex",
            r"*\shellex\contextmenuhandlers",
            "allfilesystemobjects",
            "appid",
            "applications",
            "clsid",
            "component categories",
            "directory",
            r"directory\background",
            r"directory\background\shellex",
            r"directory\shell",
            r"directory\shellex",
            "drive",
            "folder",
            r"folder\shell",
            r"folder\shellex",
            "interface",
            "mime",
            r"mime\database",
            r"mime\database\content type",
            "protocols",
            "record",
            "systemfileassociations",
            "typelib",
        ],
    ),
    (
        Base::Software,
        &[
            "classes",
            "clients",
            "microsoft",
            r"microsoft\active setup",
            r"microsoft\active setup\installed components",
            r"microsoft\cryptography",
            r"microsoft\windows",
            r"microsoft\windows\currentversion",
            r"microsoft\windows\currentversion\app paths",
            r"microsoft\windows\currentversion\explorer",
            r"microsoft\windows\currentversion\explorer\shell folders",
            r"microsoft\windows\currentversion\explorer\user shell folders",
            r"microsoft\windows\currentversion\group policy",
            r"microsoft\windows\currentversion\installer",
            r"microsoft\windows\currentversion\internet settings",
            r"microsoft\windows\currentversion\policies",
            r"microsoft\windows\currentversion\run",
            r"microsoft\windows\currentversion\runonce",
            r"microsoft\windows\currentversion\setup",
            r"microsoft\windows\currentversion\shared dlls",
            r"microsoft\windows\currentversion\shell extensions",
            r"microsoft\windows\currentversion\shell extensions\approved",
            r"microsoft\windows\currentversion\uninstall",
            r"microsoft\windows nt",
            r"microsoft\windows nt\currentversion",
            r"microsoft\windows nt\currentversion\fonts",
            r"microsoft\windows nt\currentversion\image file execution options",
            r"microsoft\windows nt\currentversion\profilelist",
            r"microsoft\windows nt\currentversion\svchost",
            r"microsoft\windows nt\currentversion\windows",
            r"microsoft\windows nt\currentversion\winlogon",
            "policies",
            r"policies\microsoft",
            r"policies\microsoft\windows",
            "registeredapplications",
        ],
    ),
    (
        Base::User,
        &[
            "appevents",
            "console",
            "control panel",
            "environment",
            "keyboard layout",
            "network",
            "printers",
            "system",
        ],
    ),
    (
        Base::ControlSet,
        &[
            "control",
            r"control\class",
            r"control\computername",
            r"control\criticaldevicedatabase",
            r"control\deviceclasses",
            r"control\filesystem",
            r"control\keyboard layouts",
            r"control\lsa",
            r"control\network",
            r"control\networkprovider",
            r"control\nls",
            r"control\print",
            r"control\safeboot",
            r"control\safeboot\minimal",
            r"control\safeboot\network",
            r"control\securityproviders",
            r"control\session manager",
            r"control\session manager\environment",
            r"control\terminal server",
            r"control\timezoneinformation",
            r"control\video",
            "enum",
            "hardware profiles",
            "services",
        ],
    ),
    (
        Base::System,
        &["driverdatabase", "mounteddevices", "select", "setup", "wpa"],
    ),
];

/// What the engine needs to spell keys one way: the current account's SID and the control set
/// `CurrentControlSet` is.
#[derive(Clone, Debug)]
pub(crate) struct Hives {
    /// Lower case.
    sid: String,
    control_set: u32,
    /// 64-bit Windows: the 32-bit view is redirected under `WOW6432Node`. On 32-bit Windows
    /// it is the registry itself.
    two_views: bool,
}

impl Hives {
    pub(crate) fn new(sid: &str, control_set: u32, two_views: bool) -> Hives {
        Hives {
            two_views,
            sid: sid.to_owned(),
            control_set,
        }
    }

    /// The key's one spelling: `hklm\…` or `hku\…`, native view, lower case, `\`-separated.
    /// None for `HKCR` and `HKCC`, which are views of other keys.
    pub(crate) fn canon(&self, key: &RegKey) -> Option<String> {
        self.parts(key).map(|parts| parts.join("\\").to_lowercase())
    }

    /// The SID of the account the engine runs as.
    pub(crate) fn account(&self) -> &str {
        &self.sid
    }

    /// The key itself, as the system is handed it: under `HKLM` or `HKU`, in the native view,
    /// with no link key of Windows' own on its way (`HKU\<SID>_Classes` for the account's
    /// `Software\Classes`, `ControlSet###` for `CurrentControlSet`, `Classes\WOW6432Node` for
    /// `WOW6432Node\Classes`, `.DEFAULT` for `S-1-5-18`), each name in the case it was given.
    /// So an implementation can open every part without following any link, and refuse one. None
    /// for `HKCR` and `HKCC`.
    pub(crate) fn real(&self, key: &RegKey) -> Option<RegKey> {
        let parts = self.parts(key)?;
        let root = if parts[0] == "HKLM" {
            RegRoot::LocalMachine
        } else {
            RegRoot::Users
        };
        Some(RegKey::new(root, &parts[1..].join("\\")))
    }

    /// [`Hives::real`]'s parts, the hive first (`HKLM` or `HKU`).
    fn parts(&self, key: &RegKey) -> Option<Vec<String>> {
        let mut parts: Vec<String> = key
            .path
            .split('\\')
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect();
        match key.root {
            RegRoot::LocalMachine => parts.insert(0, "HKLM".to_owned()),
            RegRoot::Users => {
                parts.insert(0, "HKU".to_owned());
                // HKU\S-1-5-18 is a link to HKU\.DEFAULT.
                if is(&parts, 1, "s-1-5-18") {
                    parts[1] = ".DEFAULT".to_owned();
                }
            }
            RegRoot::CurrentUser => {
                parts.insert(0, self.sid.clone());
                parts.insert(0, "HKU".to_owned());
            }
            RegRoot::ClassesRoot | RegRoot::CurrentConfig => return None,
        }
        // HKU\<SID>\Software\Classes is a link to HKU\<SID>_Classes.
        if parts.len() >= 4
            && is(&parts, 0, "hku")
            && !parts[1].to_lowercase().ends_with("_classes")
            && is(&parts, 2, "software")
            && is(&parts, 3, "classes")
        {
            let classes = format!("{}_Classes", parts[1]);
            parts.splice(1..4, [classes]);
        }
        if key.view == RegView::Bits32 && self.two_views {
            self.redirect(&mut parts);
        }
        // HKLM\SOFTWARE\WOW6432Node\Classes is a link to HKLM\SOFTWARE\Classes\WOW6432Node.
        if parts.len() >= 4 && starts(&parts, &["hklm", "software", "wow6432node", "classes"]) {
            parts.swap(2, 3);
        }
        // And some of that one's subkeys back to the shared ones.
        if parts.len() >= 5
            && starts(&parts, &["hklm", "software", "classes", "wow6432node"])
            && CLASSES_WOW_LINKS.contains(&parts[4].to_lowercase().as_str())
        {
            parts.remove(3);
        }
        if starts(&parts, &["hklm", "system", "currentcontrolset"]) {
            parts[2] = format!("ControlSet{:03}", self.control_set);
        }
        // Hardware Profiles\Current is a link to the current profile, 0001: the only one
        // Windows has kept since Vista.
        if parts.len() >= 5
            && starts(&parts, &["hklm", "system"])
            && is_control_set(&parts[2].to_lowercase())
            && is(&parts, 3, "hardware profiles")
            && is(&parts, 4, "current")
        {
            parts[4] = "0001".to_owned();
        }
        Some(parts)
    }

    /// Every key a name may reach, for what must be left alone: a merged view's key is either
    /// of the keys it shows (`HKCR\X` is `HKLM\SOFTWARE\Classes\X` and the account's
    /// `Classes\X`; `HKCC` is the current hardware profile).
    pub(crate) fn canon_all(&self, key: &RegKey) -> Vec<String> {
        let under = |root: RegRoot, base: &str| {
            let path = if key.path.is_empty() {
                base.to_owned()
            } else {
                format!("{base}\\{}", key.path)
            };
            self.canon(&RegKey::new(root, &path).in_view(key.view))
        };
        match key.root {
            RegRoot::ClassesRoot => [
                under(RegRoot::LocalMachine, r"SOFTWARE\Classes"),
                under(RegRoot::CurrentUser, r"Software\Classes"),
            ]
            .into_iter()
            .flatten()
            .collect(),
            RegRoot::CurrentConfig => under(
                RegRoot::LocalMachine,
                r"SYSTEM\CurrentControlSet\Hardware Profiles\Current",
            )
            .into_iter()
            .collect(),
            _ => self.canon(key).into_iter().collect(),
        }
    }

    /// The 32-bit view's key for a native path: `WOW6432Node` put where WOW64 redirects.
    fn redirect(&self, parts: &mut Vec<String>) {
        let lower: Vec<String> = parts.iter().map(|p| p.to_lowercase()).collect();
        if lower.iter().any(|p| p == "wow6432node") {
            return;
        }
        let at = if lower.len() >= 2 && lower[..2] == ["hklm", "software"] {
            let below = lower[2..].join("\\");
            if lower.len() >= 4 && lower[2] == "classes" {
                // Classes is shared, but for a few of its subkeys.
                REDIRECTED_CLASSES.contains(&lower[3].as_str()).then_some(3)
            } else if SHARED_HKLM_SOFTWARE
                .iter()
                .any(|s| below == *s || below.starts_with(&format!("{s}\\")))
            {
                None
            } else {
                Some(2)
            }
        } else if lower.len() >= 3
            && lower[0] == "hku"
            && lower[1].ends_with("_classes")
            && REDIRECTED_CLASSES.contains(&lower[2].as_str())
        {
            Some(2)
        } else {
            // HKU\<SID>\Software and the rest of HKLM are shared.
            None
        };
        if let Some(at) = at {
            parts.insert(at, "WOW6432Node".to_owned());
        }
    }

    /// A key Windows can't do without, never removed whole: a hive (`HKLM\SOFTWARE`,
    /// `HKLM\SYSTEM`, `HKLM\SAM`, `HKLM\SECURITY`, `HKLM\HARDWARE`, `HKLM\BCD00000000`,
    /// `HKLM\COMPONENTS`, `HKLM\DRIVERS`, `HKU\<SID>`, `HKU\<SID>_Classes`, the roots
    /// themselves), a control set, and the trunks every program's keys hang from, in both
    /// views ([`TRUNKS`]).
    pub(crate) fn is_trunk(canon: &str) -> bool {
        // Both views at once: the 32-bit view's trunks are the native ones with WOW6432Node.
        let loose = Self::loose(canon);
        let parts: Vec<&str> = loose.split('\\').collect();
        if parts.len() <= 2 {
            return true;
        }
        let (base, rest) = match parts.as_slice() {
            ["hklm", "software", "classes", rest @ ..] => (Base::Classes, rest),
            ["hku", c, rest @ ..] if c.ends_with("_classes") => (Base::Classes, rest),
            ["hklm", "software", rest @ ..] | ["hku", _, "software", rest @ ..] => {
                (Base::Software, rest)
            }
            ["hku", _, rest @ ..] => (Base::User, rest),
            ["hklm", "system", set, rest @ ..] if is_control_set(set) => (Base::ControlSet, rest),
            ["hklm", "system", rest @ ..] => (Base::System, rest),
            _ => return false,
        };
        let rest = rest.join("\\");
        rest.is_empty()
            || TRUNKS
                .iter()
                .any(|(b, keys)| *b == base && keys.contains(&rest.as_str()))
    }

    /// A spelling for the guard with every `WOW6432Node` left out: own keys and exclusions are
    /// matched in both views, so a mistake in the table above errs on the side of leaving a key
    /// alone.
    pub(crate) fn loose(canon: &str) -> String {
        canon
            .split('\\')
            .filter(|p| *p != "wow6432node")
            .collect::<Vec<_>>()
            .join("\\")
    }
}

/// Whether part `i` is `name`, without regard to case.
fn is(parts: &[String], i: usize, name: &str) -> bool {
    parts.get(i).is_some_and(|p| p.eq_ignore_ascii_case(name))
}

/// Whether the parts start with these names, without regard to case.
fn starts(parts: &[String], names: &[&str]) -> bool {
    parts.len() >= names.len() && names.iter().enumerate().all(|(i, n)| is(parts, i, n))
}

fn is_control_set(part: &str) -> bool {
    part == "currentcontrolset"
        || part
            .strip_prefix("controlset")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hives() -> Hives {
        Hives::new("S-1-5-21-9-9-9-1001", 2, true)
    }

    fn c(root: RegRoot, path: &str) -> String {
        hives().canon(&RegKey::new(root, path)).expect("canon")
    }

    fn c32(root: RegRoot, path: &str) -> String {
        hives()
            .canon(&RegKey::new(root, path).in_view(RegView::Bits32))
            .expect("canon")
    }

    #[test]
    fn one_key_one_spelling() {
        use RegRoot::*;
        let sid = "s-1-5-21-9-9-9-1001";
        // HKCU is HKU\<SID>; its Classes is HKU\<SID>_Classes.
        assert_eq!(
            c(CurrentUser, r"Software\App"),
            format!(r"hku\{sid}\software\app")
        );
        assert_eq!(
            c(Users, &format!(r"{sid}\Software\App")),
            c(CurrentUser, r"Software\App")
        );
        assert_eq!(
            c(CurrentUser, r"Software\Classes\.txt"),
            format!(r"hku\{sid}_classes\.txt")
        );
        // HKU\S-1-5-18 is a link to HKU\.DEFAULT.
        assert_eq!(c(Users, r"S-1-5-18\Software"), r"hku\.default\software");
        // HKCU\Software is shared by both views; HKLM\SOFTWARE is redirected.
        assert_eq!(
            c32(CurrentUser, r"Software\App"),
            c(CurrentUser, r"Software\App")
        );
        assert_eq!(
            c32(LocalMachine, r"SOFTWARE\App"),
            r"hklm\software\wow6432node\app"
        );
        assert_eq!(
            c32(LocalMachine, r"SOFTWARE\App"),
            c(LocalMachine, r"SOFTWARE\WOW6432Node\App")
        );
        assert_eq!(
            c32(LocalMachine, r"SOFTWARE\WOW6432Node\App"),
            r"hklm\software\wow6432node\app"
        );
        // Shared keys under HKLM\SOFTWARE.
        assert_eq!(
            c32(LocalMachine, r"SOFTWARE\Policies\X"),
            r"hklm\software\policies\x"
        );
        assert_eq!(
            c32(
                LocalMachine,
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\a.exe"
            ),
            r"hklm\software\microsoft\windows\currentversion\app paths\a.exe"
        );
        assert_eq!(
            c32(
                LocalMachine,
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run"
            ),
            r"hklm\software\wow6432node\microsoft\windows\currentversion\run"
        );
        // Classes: shared but for a few subkeys.
        assert_eq!(
            c32(LocalMachine, r"SOFTWARE\Classes\.txt"),
            r"hklm\software\classes\.txt"
        );
        assert_eq!(
            c32(LocalMachine, r"SOFTWARE\Classes\CLSID\{X}"),
            r"hklm\software\classes\wow6432node\clsid\{x}"
        );
        assert_eq!(
            c(LocalMachine, r"SOFTWARE\WOW6432Node\Classes\CLSID\{X}"),
            r"hklm\software\classes\wow6432node\clsid\{x}"
        );
        assert_eq!(
            c(LocalMachine, r"SOFTWARE\Classes\WOW6432Node\TypeLib\{X}"),
            r"hklm\software\classes\typelib\{x}"
        );
        assert_eq!(
            c32(CurrentUser, r"Software\Classes\CLSID\{X}"),
            format!(r"hku\{sid}_classes\wow6432node\clsid\{{x}}")
        );
        // CurrentControlSet is the control set Select\Current names.
        assert_eq!(
            c(LocalMachine, r"SYSTEM\CurrentControlSet\Services\X"),
            c(LocalMachine, r"SYSTEM\ControlSet002\Services\X")
        );
        assert_ne!(
            c(LocalMachine, r"SYSTEM\CurrentControlSet\Services\X"),
            c(LocalMachine, r"SYSTEM\ControlSet001\Services\X")
        );
        // The merged views have no spelling of their own.
        assert_eq!(hives().canon(&RegKey::new(ClassesRoot, r".txt")), None);
        assert_eq!(
            hives().canon(&RegKey::new(CurrentConfig, r"Software")),
            None
        );
    }

    /// What the system is handed: the key itself, no link of Windows' own on its way, each
    /// name in its case (a key it creates gets that name).
    #[test]
    fn the_real_key_keeps_its_case_and_has_no_link_on_its_way() {
        use RegRoot::*;
        let real = |key: RegKey| hives().real(&key).expect("real").to_string();
        assert_eq!(
            real(RegKey::new(CurrentUser, r"Software\Classes\.Txt\Shell")),
            r"HKU\S-1-5-21-9-9-9-1001_Classes\.Txt\Shell"
        );
        assert_eq!(
            real(RegKey::new(
                LocalMachine,
                r"SYSTEM\CurrentControlSet\Services\Svc"
            )),
            r"HKLM\SYSTEM\ControlSet002\Services\Svc"
        );
        assert_eq!(
            real(RegKey::new(LocalMachine, r"SOFTWARE\Vendor\App").in_view(RegView::Bits32)),
            r"HKLM\SOFTWARE\WOW6432Node\Vendor\App"
        );
        assert_eq!(
            real(RegKey::new(
                LocalMachine,
                r"SOFTWARE\WOW6432Node\Classes\CLSID\{A}"
            )),
            r"HKLM\SOFTWARE\Classes\WOW6432Node\CLSID\{A}"
        );
        assert_eq!(
            real(RegKey::new(Users, r"S-1-5-18\Software\X")),
            r"HKU\.DEFAULT\Software\X"
        );
        assert_eq!(
            real(RegKey::new(
                LocalMachine,
                r"SYSTEM\CurrentControlSet\Hardware Profiles\Current\Software"
            )),
            r"HKLM\SYSTEM\ControlSet002\Hardware Profiles\0001\Software"
        );
        assert_eq!(hives().real(&RegKey::new(ClassesRoot, ".txt")), None);
    }

    #[test]
    fn trunks() {
        use RegRoot::*;
        for (root, path) in [
            (LocalMachine, ""),
            (LocalMachine, "SOFTWARE"),
            (LocalMachine, "SYSTEM"),
            (LocalMachine, "SAM"),
            (LocalMachine, "SECURITY"),
            (LocalMachine, "HARDWARE"),
            (LocalMachine, "BCD00000000"),
            (LocalMachine, "COMPONENTS"),
            (LocalMachine, "DRIVERS"),
            (LocalMachine, r"SYSTEM\CurrentControlSet"),
            (LocalMachine, r"SYSTEM\ControlSet001"),
            (LocalMachine, r"SYSTEM\CurrentControlSet\Services"),
            (LocalMachine, r"SOFTWARE\Microsoft"),
            (LocalMachine, r"SOFTWARE\Classes"),
            (LocalMachine, r"SOFTWARE\WOW6432Node"),
            (Users, ""),
            (Users, "S-1-5-21-9-9-9-1001"),
            (Users, "S-1-5-21-9-9-9-1001_Classes"),
            (Users, ".DEFAULT"),
            (CurrentUser, ""),
            (CurrentUser, "Software"),
            (CurrentUser, r"Software\Classes"),
            (CurrentUser, r"Software\Microsoft"),
        ] {
            assert!(Hives::is_trunk(&c(root, path)), "{root:?} {path}");
        }
        for (root, path) in [
            (LocalMachine, r"SOFTWARE\Vendor"),
            (LocalMachine, r"SOFTWARE\WOW6432Node\Vendor"),
            (LocalMachine, r"SYSTEM\CurrentControlSet\Services\OldDriver"),
            (CurrentUser, r"Software\Vendor"),
            (CurrentUser, r"Software\Classes\.oldext"),
        ] {
            assert!(!Hives::is_trunk(&c(root, path)), "{root:?} {path}");
        }
    }
}
