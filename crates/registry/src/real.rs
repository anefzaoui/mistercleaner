//! Windows' own links: `HKCU\Software\Classes` is `HKU\<SID>_Classes`, and the classes of 32-bit
//! programs (`Software\Wow6432Node\Classes`) are in `Software\Classes\Wow6432Node`. A [`Pc`]
//! follows no link, so the rules' questions go through [`Real`], which names the key itself. What
//! is found keeps the name people know.

use mcl_changes::{NamedValue, RegKey, RegRoot, RegTree, RegView};

use crate::{Listed, Pc, There, Unread};

/// The parts of the classes that 32-bit programs have of their own; both views share the others
/// (Microsoft: "Registry Keys Affected by WOW64").
const APART: [&str; 5] = [
    "CLSID",
    "DirectShow",
    "Interface",
    "Media Type",
    "MediaFoundation",
];

/// `key` by the name that leads through no link of Windows' own.
pub fn real_key(pc: &dyn Pc, key: &RegKey) -> Result<RegKey, Unread> {
    if !matches!(key.root, RegRoot::CurrentUser | RegRoot::LocalMachine) {
        return Ok(key.clone());
    }
    let mut parts = key.path.split('\\').filter(|p| !p.is_empty());
    let mut next_is = |name: &str| parts.next().is_some_and(|p| p.eq_ignore_ascii_case(name));
    if !next_is("Software") || !next_is("Classes") {
        return Ok(key.clone());
    }
    let everyones = key.root == RegRoot::LocalMachine;
    let of_32_bit = key.view == RegView::Bits32 && pc.two_views();
    if everyones && !of_32_bit {
        return Ok(key.clone());
    }
    let mut real = if everyones {
        RegKey::new(key.root, r"Software\Classes")
    } else {
        pc.account_classes()?
    };
    let mut parts = parts.peekable();
    let apart = |part: &&str| APART.iter().any(|a| part.eq_ignore_ascii_case(a));
    if of_32_bit && parts.peek().is_some_and(apart) {
        real = real.child("Wow6432Node");
    }
    Ok(parts.fold(real, |key, part| key.child(part)))
}

/// A PC, asked for each key by its real name.
pub(crate) struct Real<'a>(pub &'a dyn Pc);

impl Pc for Real<'_> {
    fn two_views(&self) -> bool {
        self.0.two_views()
    }
    fn windows(&self) -> Option<String> {
        self.0.windows()
    }
    fn expand(&self, text: &str) -> String {
        self.0.expand(text)
    }
    fn account_classes(&self) -> Result<RegKey, Unread> {
        self.0.account_classes()
    }
    fn roams(&self) -> bool {
        self.0.roams()
    }
    fn values(&self, key: &RegKey) -> Result<Listed<NamedValue>, Unread> {
        self.0.values(&real_key(self.0, key)?)
    }
    fn keys(&self, key: &RegKey) -> Result<Listed<String>, Unread> {
        self.0.keys(&real_key(self.0, key)?)
    }
    fn key_exists(&self, key: &RegKey) -> Result<bool, Unread> {
        self.0.key_exists(&real_key(self.0, key)?)
    }
    fn tree(&self, key: &RegKey) -> Result<Option<RegTree>, Unread> {
        self.0.tree(&real_key(self.0, key)?)
    }
    fn at(&self, path: &str) -> There {
        self.0.at(path)
    }
    fn program(&self, command: &str) -> There {
        self.0.program(command)
    }
}
