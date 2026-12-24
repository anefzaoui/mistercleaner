//! COM classes: which library or program is behind a class id, as the registry has it. A class is
//! registered apart for 64-bit and for 32-bit programs, for the account and for the computer.

use crate::Runs;
use crate::tasks::Classes;

/// Whose registry, and which view of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Root {
    Account,
    /// The computer's, 64-bit programs' view (on 32-bit Windows: the only one).
    Machine,
    /// The computer's, 32-bit programs' view.
    Machine32,
}

/// A registry value's data, as far as it is needed here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Data {
    Text(String),
    Other,
}

/// A key is there, but can't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unread;

/// The registry, reading only. A key that isn't there has nothing in it.
pub trait Registry {
    /// Whether 32-bit programs have a view of their own (64-bit Windows).
    fn two_views(&self) -> bool;
    fn keys(&self, root: Root, key: &str) -> Result<Vec<String>, Unread>;
    fn values(&self, root: Root, key: &str) -> Result<Vec<(String, Data)>, Unread>;
}

/// The values of one key.
#[derive(Clone, Debug, Default)]
pub struct Values(Vec<(String, Data)>);

impl Values {
    pub fn of(reg: &dyn Registry, root: Root, key: &str) -> Result<Values, Unread> {
        reg.values(root, key).map(Values)
    }

    /// The values of `key` as Windows shows them in its one list of classes: the account's, and
    /// the computer's where the account has none of that name.
    pub fn merged(reg: &dyn Registry, key: &str) -> Result<Values, Unread> {
        let mut out = Values::of(reg, Root::Account, key)?;
        for (name, data) in Values::of(reg, Root::Machine, key)?.0 {
            if !out.has(&name) {
                out.0.push((name, data));
            }
        }
        Ok(out)
    }

    /// Whether there is a value of that name, whatever is in it.
    pub fn has(&self, name: &str) -> bool {
        self.0.iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
    }

    /// The text of a value (`""`: the key's own), without what surrounds it; none when it is empty.
    pub fn text(&self, name: &str) -> Option<&str> {
        self.0.iter().find_map(|(n, data)| match data {
            Data::Text(t) if n.eq_ignore_ascii_case(name) => {
                Some(t.trim()).filter(|t| !t.is_empty())
            }
            _ => None,
        })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(n, _)| n.as_str())
    }
}

/// `s` as a class id in its one form (`{0F87369F-...}`, capitals); none when it isn't one.
pub fn guid(s: &str) -> Option<String> {
    let s = s.trim();
    let inner = s.strip_prefix('{')?.strip_suffix('}')?;
    let shaped = inner.len() == 36
        && inner.bytes().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == b'-',
            _ => c.is_ascii_hexdigit(),
        });
    shaped.then(|| s.to_uppercase())
}

/// What the registry says of a class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Class {
    pub name: Option<String>,
    pub runs: Runs,
    /// Registered for 32-bit programs only.
    pub only_32: bool,
}

/// The class `id` ([`guid`]'s form), where a 64-bit program finds it first; none when it isn't
/// registered anywhere. A place on the way that can't be read may hold it: then its file isn't known,
/// and what later places say doesn't matter.
pub fn class(reg: &dyn Registry, id: &str) -> Option<Class> {
    let native = r"Software\Classes\CLSID";
    let mut places = vec![
        (Root::Account, native, false),
        (Root::Machine, native, false),
    ];
    if reg.two_views() {
        places.push((Root::Account, r"Software\Classes\Wow6432Node\CLSID", true));
        places.push((Root::Machine32, native, true));
    }
    let mut named = None;
    for (root, classes, only_32) in places {
        let key = format!(r"{classes}\{id}");
        let own = Values::of(reg, root, &key);
        let name = own.as_ref().ok().and_then(|v| v.text(""));
        named = name.map(str::to_string).or(named);
        // Windows may refuse the key and still show what is in it.
        let (runs, only_32) = match (server(reg, root, &key), own) {
            (Ok(Some(runs)), _) => (runs, only_32),
            (Err(Unread), _) | (_, Err(Unread)) => {
                (Runs::Nothing("its class couldn't be read"), false)
            }
            (Ok(None), Ok(_)) => continue,
        };
        return Some(Class {
            name: named,
            runs,
            only_32,
        });
    }
    named.map(|name| Class {
        name: Some(name),
        runs: Runs::Nothing("its class names no file"),
        only_32: false,
    })
}

/// What is behind the class in `key`: its library, else its program.
fn server(reg: &dyn Registry, root: Root, key: &str) -> Result<Option<Runs>, Unread> {
    let at = |sub: &str| Values::of(reg, root, &format!(r"{key}\{sub}"));
    let library = at("InprocServer32")?;
    if let Some(file) = library.text("") {
        // .NET's loader stands there for every class written with it; the class's own file is
        // beside it.
        let own = library.text("CodeBase").and_then(file_url);
        return Ok(Some(Runs::Library(match own {
            Some(own) if is_dotnet(file) => own,
            _ => file.trim_matches('"').into(),
        })));
    }
    let program = at("LocalServer32")?;
    Ok(program.text("").map(|c| Runs::Command(c.into())))
}

fn is_dotnet(file: &str) -> bool {
    let name = file.trim_matches('"').rsplit(['\\', '/']).next();
    name.is_some_and(|n| n.eq_ignore_ascii_case("mscoree.dll"))
}

/// The path in `file:///C:/App/a.dll`; none for any other address.
fn file_url(s: &str) -> Option<String> {
    let start = s.get(..8)?;
    if !start.eq_ignore_ascii_case("file:///") {
        return None;
    }
    Some(s[8..].replace("%20", " ").replace('/', "\\"))
}

/// The classes of a registry, for a task that names one.
pub struct Registered<'a>(pub &'a dyn Registry);

impl Classes for Registered<'_> {
    fn file(&self, id: &str) -> Runs {
        match guid(id).and_then(|id| class(self.0, &id)) {
            Some(c) => c.runs,
            None => Runs::Nothing("its class isn't registered"),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A made-up registry.
    #[derive(Default)]
    pub(crate) struct Made {
        values: Vec<(Root, String, String, Data)>,
        refused: Vec<(Root, String)>,
        pub one_view: bool,
    }

    impl Made {
        pub(crate) fn set(mut self, root: Root, key: &str, name: &str, text: &str) -> Made {
            let data = Data::Text(text.into());
            self.values.push((root, key.into(), name.into(), data));
            self
        }

        pub(crate) fn refuse(mut self, root: Root, key: &str) -> Made {
            self.refused.push((root, key.into()));
            self
        }

        fn may(&self, root: Root, key: &str) -> Result<(), Unread> {
            let no = |r: &(Root, String)| r.0 == root && r.1.eq_ignore_ascii_case(key);
            if self.refused.iter().any(no) {
                return Err(Unread);
            }
            Ok(())
        }
    }

    impl Registry for Made {
        fn two_views(&self) -> bool {
            !self.one_view
        }
        fn keys(&self, root: Root, key: &str) -> Result<Vec<String>, Unread> {
            self.may(root, key)?;
            let under = format!("{}\\", key.to_lowercase());
            let mut out: Vec<String> = Vec::new();
            for (r, k, ..) in &self.values {
                if *r == root && k.to_lowercase().starts_with(&under) {
                    let name = k[under.len()..].split('\\').next().unwrap();
                    if !out.iter().any(|o| o.eq_ignore_ascii_case(name)) {
                        out.push(name.into());
                    }
                }
            }
            Ok(out)
        }
        fn values(&self, root: Root, key: &str) -> Result<Vec<(String, Data)>, Unread> {
            self.may(root, key)?;
            let of = self.values.iter();
            Ok(of
                .filter(|v| v.0 == root && v.1.eq_ignore_ascii_case(key))
                .map(|v| (v.2.clone(), v.3.clone()))
                .collect())
        }
    }

    pub(crate) const ID: &str = "{0F87369F-A4E5-4CFC-BD3E-73E6154572DD}";

    pub(crate) fn server_key(wow: bool, id: &str) -> String {
        let node = if wow { r"Wow6432Node\" } else { "" };
        format!(r"Software\Classes\{node}CLSID\{id}\InprocServer32")
    }

    #[test]
    fn a_class_id_has_one_form() {
        assert_eq!(
            guid(&format!(" {} ", ID.to_lowercase())).as_deref(),
            Some(ID)
        );
        for s in [
            "",
            "{}",
            &ID[1..],
            "{0F87369F-A4E5-4CFC-BD3E-73E6154572D}",
            "{0F87369F_A4E5-4CFC-BD3E-73E6154572DD}",
            "{0F87369F-A4E5-4CFC-BD3E-73E6154572DG}",
            "-{0F87369F-A4E5-4CFC-BD3E-73E6154572DD}",
            "{éF87369F-A4E5-4CFC-BD3E-73E6154572D}",
        ] {
            assert_eq!(guid(s), None, "{s}");
        }
    }

    /// The account's class comes before the computer's, a 64-bit one before a 32-bit one.
    #[test]
    fn a_class_is_found_in_both_views() {
        let library = |s: &str| Runs::Library(s.into());
        let reg = Made::default().set(Root::Machine32, &server_key(false, ID), "", "old.dll");
        let found = class(&reg, ID).unwrap();
        assert_eq!((found.runs, found.only_32), (library("old.dll"), true));

        let reg = reg.set(Root::Account, &server_key(true, ID), "", "mine32.dll");
        assert_eq!(class(&reg, ID).unwrap().runs, library("mine32.dll"));

        let reg = reg.set(Root::Machine, &server_key(false, ID), "", "new.dll");
        let found = class(&reg, ID).unwrap();
        assert_eq!((found.runs, found.only_32), (library("new.dll"), false));

        let reg = reg.set(Root::Account, &server_key(false, ID), "", "mine.dll");
        assert_eq!(class(&reg, ID).unwrap().runs, library("mine.dll"));
    }

    #[test]
    fn thirty_two_bit_windows_has_one_view() {
        let mut reg = Made::default().set(Root::Machine32, &server_key(false, ID), "", "old.dll");
        reg.one_view = true;
        assert_eq!(class(&reg, ID), None);
    }

    /// A key that Windows refuses is no key that isn't there.
    #[test]
    fn a_class_that_cant_be_read_is_said() {
        let unread = Runs::Nothing("its class couldn't be read");
        let key = format!(r"Software\Classes\CLSID\{ID}");
        let old = || Made::default().set(Root::Machine32, &server_key(false, ID), "", "old.dll");
        for refused in [
            key.clone(),
            format!(r"{key}\InprocServer32"),
            format!(r"{key}\LocalServer32"),
        ] {
            for root in [Root::Account, Root::Machine] {
                let found = class(&old().refuse(root, &refused), ID).unwrap();
                assert_eq!((found.runs, found.only_32), (unread.clone(), false));
            }
        }
        let reg = Made::default().refuse(Root::Machine, &key);
        assert_eq!(Registered(&reg).file(ID), unread);
        // The library was read: what is refused beside it doesn't matter.
        let reg = Made::default()
            .set(Root::Machine, &server_key(false, ID), "", "new.dll")
            .refuse(Root::Machine, &format!(r"{key}\LocalServer32"));
        assert_eq!(
            class(&reg, ID).unwrap().runs,
            Runs::Library("new.dll".into())
        );
    }

    #[test]
    fn a_dotnet_class_names_its_own_file() {
        let key = server_key(false, ID);
        let of = |base: &str| {
            let reg = Made::default()
                .set(Root::Machine, &key, "", "mscoree.dll")
                .set(Root::Machine, &key, "CodeBase", base);
            class(&reg, ID).unwrap().runs
        };
        assert_eq!(
            of("file:///C:/My%20App/ext.dll"),
            Runs::Library(r"C:\My App\ext.dll".into())
        );
        assert_eq!(
            of("https://example.com/ext.dll"),
            Runs::Library("mscoree.dll".into())
        );
    }

    #[test]
    fn a_class_without_a_file_or_that_isnt_there() {
        let key = format!(r"Software\Classes\CLSID\{ID}");
        let reg = Made::default().set(Root::Machine, &key, "", "Example Class");
        let found = class(&reg, ID).unwrap();
        assert_eq!(found.name.as_deref(), Some("Example Class"));
        assert_eq!(found.runs, Runs::Nothing("its class names no file"));
        let not = Runs::Nothing("its class isn't registered");
        assert_eq!(Registered(&Made::default()).file(ID), not);
        assert_eq!(Registered(&reg).file("no id"), not);
        let program = format!(r"{key}\LocalServer32");
        let reg = reg.set(Root::Machine, &program, "", r#""C:\a.exe" /x"#);
        assert_eq!(
            Registered(&reg).file(ID),
            Runs::Command(r#""C:\a.exe" /x"#.into())
        );
    }
}
