//! What programs add to the menu of the right mouse button, for files, folders, drives and the
//! desktop: classic commands (`shell`), handlers (`shellex\ContextMenuHandlers`), and what a package
//! brings (its manifest, Windows 10 and 11).
//!
//! No handler is loaded to ask what it calls itself: its code would run in Mister Cleaner. So a
//! handler goes by the name it is registered with.

use roxmltree::{Document, Node};

use crate::classes::{self, Registry, Root, Unread, Values, guid};
use crate::names::{self, Name, Texts};
use crate::{Listed, Row, Rule, Runs};

/// The most entries of one place.
pub const MOST_ENTRIES: usize = 1000;

/// The longest manifest read, in bytes.
pub const MOST_XML: usize = 1 << 20;

/// What is right-clicked: its key under `Software\Classes`, and in words.
const PLACES: [(&str, &str); 7] = [
    ("*", "Files"),
    ("AllFilesystemObjects", "Files and folders"),
    ("Directory", "Folders"),
    ("Folder", "Folders and places"),
    ("Drive", "Drives"),
    (r"Directory\Background", "Inside a folder"),
    ("DesktopBackground", "Desktop"),
];

/// Classes that Windows doesn't load any more, by order of the account or of the computer.
const BLOCKED: &str = r"Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked";

/// A package of the account, with its manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub full_name: String,
    /// The name people see.
    pub name: String,
    pub publisher: Option<String>,
    pub folder: String,
    /// None: it couldn't be read.
    pub manifest: Option<String>,
}

/// The account's packages, and whether their list could be read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Packages {
    pub all: Vec<Package>,
    pub unread: bool,
}

/// The classes that are switched off; none when that can't be read.
fn blocked(reg: &dyn Registry) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for root in [Root::Account, Root::Machine] {
        let values = Values::of(reg, root, BLOCKED).ok()?;
        out.extend(values.names().filter_map(guid));
    }
    Some(out)
}

/// Every entry.
pub fn list(reg: &dyn Registry, texts: &dyn Texts, packages: &Packages) -> Listed {
    let mut out = Listed::default();
    let blocked = blocked(reg);
    let list = Reader {
        reg,
        texts,
        blocked: blocked.as_deref(),
    };
    // `Software\Classes` is the same in both views; only the classes behind the handlers differ.
    // Windows shows the account's keys and the computer's as one, so an entry in both is one here.
    for (key, starts) in PLACES {
        for (sub, handlers) in [("shell", false), (r"shellex\ContextMenuHandlers", true)] {
            let key = format!(r"Software\Classes\{key}\{sub}");
            let mut names: Vec<(String, Whose)> = Vec::new();
            for (root, whose, word) in [
                (Root::Account, Whose::Account, "account"),
                (Root::Machine, Whose::Computer, "computer"),
            ] {
                let Ok(found) = reg.keys(root, &key) else {
                    let place = format!("{starts} ({word})");
                    if !out.unread.contains(&place) {
                        out.unread.push(place);
                    }
                    continue;
                };
                out.cut |= found.len() > MOST_ENTRIES;
                for name in found.into_iter().take(MOST_ENTRIES) {
                    let low = name.to_lowercase();
                    match names.iter_mut().find(|(n, _)| n.to_lowercase() == low) {
                        Some((_, of)) => *of = Whose::Both,
                        None => names.push((name, whose)),
                    }
                }
            }
            for (name, whose) in &names {
                let place = Place {
                    whose: *whose,
                    key: format!(r"{key}\{name}"),
                    starts,
                };
                let row = if handlers {
                    Some(list.handler(&place, name))
                } else {
                    list.command(&place, name)
                };
                out.rows.extend(row);
            }
        }
    }
    if packages.unread {
        out.unread.push("Apps from the Store".into());
    }
    for package in &packages.all {
        match list.packaged(package) {
            Some(rows) => out.rows.extend(rows),
            None => out.unread.push(package.name.clone()),
        }
    }
    out.unread.dedup();
    out.finish()
}

/// In whose registry an entry stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Whose {
    Account,
    Computer,
    Both,
}

struct Place {
    whose: Whose,
    /// The entry's own key.
    key: String,
    starts: &'static str,
}

impl Place {
    fn row(&self, name: String) -> Row {
        let mut row = Row::new(self.key.to_lowercase(), name, Rule::Menu);
        row.starts = self.starts.into();
        row.notes.push(
            match self.whose {
                Whose::Account => "Only for this account.",
                Whose::Computer => "For everyone on this PC.",
                Whose::Both => {
                    "This account and the computer both have it. Windows makes one entry of them."
                }
            }
            .into(),
        );
        row
    }

    /// The entry's values as Windows shows them, the account's and the computer's as one.
    fn values(&self, reg: &dyn Registry, sub: &str) -> Result<Values, Unread> {
        Values::merged(reg, &format!("{}{sub}", self.key))
    }
}

struct Reader<'a> {
    reg: &'a dyn Registry,
    texts: &'a dyn Texts,
    /// None: it couldn't be read which classes are switched off.
    blocked: Option<&'a [String]>,
}

impl Reader<'_> {
    /// Whether the class `id` may be loaded.
    fn allowed(&self, id: &str) -> Option<bool> {
        Some(!self.blocked?.iter().any(|b| b == id))
    }

    /// A classic command; none for one that no menu ever shows.
    fn command(&self, place: &Place, verb: &str) -> Option<Row> {
        let Ok(own) = place.values(self.reg, "") else {
            let mut row = place.row(verb.into());
            row.on = None;
            row.runs = vec![Runs::Nothing("Windows didn't let it be read")];
            return Some(row);
        };
        // For programs that ask for it by name.
        if own.has("ProgrammaticAccessOnly") {
            return None;
        }
        let (mut name, mut unloaded) = (None, false);
        for written in [own.text("MUIVerb"), own.text("")] {
            match names::name(written, self.texts) {
                Name::Is(s) => {
                    name = Some(names::without_mark(&s));
                    break;
                }
                Name::Unloaded => unloaded = true,
                Name::None => {}
            }
        }
        let mut row = place.row(name.clone().unwrap_or_else(|| verb.into()));
        if name.is_none() && unloaded {
            row.notes
                .push("Its name couldn't be loaded, so this is its key.".into());
        }
        if own.has("Extended") {
            row.notes
                .push("Shown only while the Shift key is held.".into());
        }
        row.icon = own.text("Icon").map(str::to_string);
        row.on = Some(!own.has("LegacyDisable"));
        let (runs, class) = self.behind(place, &own);
        row.runs = vec![runs];
        if let Some(class) = class
            && row.on == Some(true)
        {
            row.on = self.allowed(&class);
        }
        Some(row)
    }

    /// What a classic command starts, and the class that does it when there is one.
    fn behind(&self, place: &Place, own: &Values) -> (Runs, Option<String>) {
        if own.has("SubCommands") || own.has("ExtendedSubCommandsKey") {
            return (Runs::Nothing("opens a menu of its own"), None);
        }
        let command = place.values(self.reg, r"\command");
        let drop = place.values(self.reg, r"\DropTarget");
        let of = |v: &Result<Values, Unread>, name| {
            let v = v.as_ref().ok()?;
            guid(v.text(name)?)
        };
        // As Windows asks: a class that does it comes before a command line.
        let class = own
            .text("ExplorerCommandHandler")
            .and_then(guid)
            .or_else(|| of(&command, "DelegateExecute"))
            .or_else(|| of(&drop, "CLSID"));
        if let Some(id) = class {
            return (self.file_of(&id).0, Some(id));
        }
        let runs = match command {
            Err(Unread) => Runs::Nothing("Windows didn't let it be read"),
            Ok(c) => match c.text("") {
                Some(line) => Runs::Command(line.into()),
                None => Runs::Nothing("names no file"),
            },
        };
        (runs, None)
    }

    /// The file and the name of a class, and whether only 32-bit programs have it.
    fn file_of(&self, id: &str) -> (Runs, Option<String>, bool) {
        match classes::class(self.reg, id) {
            Some(c) => (c.runs, c.name, c.only_32),
            None => (Runs::Nothing("its class isn't registered"), None, false),
        }
    }

    fn handler(&self, place: &Place, key: &str) -> Row {
        let Ok(own) = place.values(self.reg, "") else {
            let mut row = place.row(key.into());
            row.on = None;
            row.runs = vec![Runs::Nothing("Windows didn't let it be read")];
            return row;
        };
        let written = own.text("");
        // Windows takes the key's value for the class, else the key's name.
        let class = written.and_then(guid).or_else(|| guid(key));
        // Other tools switch a handler off by spoiling its class id.
        let spoiled = [written.unwrap_or_default(), key]
            .into_iter()
            .find_map(spoiled);
        let Some(id) = class.clone().or(spoiled) else {
            let mut row = place.row(key.into());
            row.on = Some(false);
            row.runs = vec![Runs::Nothing("names no class")];
            row.notes
                .push("Windows can't load it: it names no class.".into());
            return row;
        };
        let (runs, named, only_32) = self.file_of(&id);
        // A key that is only a class id says nothing to a person; its class may.
        let name = if key.contains(&id[1..37]) || key.to_uppercase().contains(&id) {
            match names::name(named.as_deref(), self.texts) {
                Name::Is(s) => s,
                _ => key.into(),
            }
        } else {
            key.into()
        };
        let mut row = place.row(name);
        row.runs = vec![runs];
        if class.is_some() {
            row.on = self.allowed(&id);
        } else {
            row.on = Some(false);
            row.notes
                .push("Its class id was changed so that Windows doesn't find it.".into());
        }
        if row.on == Some(false) && class.is_some() {
            row.notes
                .push("Its class is on Windows' list of blocked ones.".into());
        }
        if only_32 {
            row.notes
                .push("Only 32-bit programs show it, not File Explorer.".into());
        }
        row
    }

    /// What a package adds; none when its manifest can't be read.
    fn packaged(&self, p: &Package) -> Option<Vec<Row>> {
        let xml = p.manifest.as_deref().filter(|x| x.len() <= MOST_XML)?;
        // Most packages have nothing of the kind: they aren't taken apart.
        if !xml.contains(MENUS) {
            return Some(Vec::new());
        }
        let doc = Document::parse(xml.trim_start_matches('\u{feff}')).ok()?;
        let mut found: Vec<(&'static str, String)> = Vec::new();
        let elements = |name: &'static str| {
            doc.descendants()
                .filter(move |n| n.is_element() && n.tag_name().name() == name)
        };
        for verb in elements("Verb") {
            let Some(item) = verb
                .parent_element()
                .filter(|i| i.has_tag_name_of("ItemType"))
            else {
                continue;
            };
            let (Some(what), Some(id)) = (
                item.attribute("Type"),
                verb.attribute("Clsid").and_then(any_guid),
            ) else {
                continue;
            };
            let starts = PLACES
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(what.trim()))
                .map_or("Some kinds of files", |(_, words)| *words);
            if !found.contains(&(starts, id.clone())) {
                found.push((starts, id));
            }
        }
        let rows = found.into_iter().map(|(starts, id)| {
            let key = format!("package\n{}\n{starts}\n{id}", p.full_name.to_lowercase());
            let mut row = Row::new(key, p.name.clone(), Rule::Menu);
            row.starts = starts.into();
            row.on = self.allowed(&id);
            row.notes
                .push("It came with an app, and goes with it.".into());
            if row.on == Some(false) {
                row.notes
                    .push("Its class is on Windows' list of blocked ones.".into());
            }
            let file = elements("Class")
                .filter(|c| c.attribute("Id").and_then(any_guid).as_ref() == Some(&id))
                .find_map(|c| {
                    let server = c.parent_element();
                    c.attribute("Path")
                        .or_else(|| server.and_then(|s| s.attribute("Executable")))
                });
            row.runs = vec![match file {
                Some(file) => Runs::InPackage {
                    folder: p.folder.clone(),
                    file: file.trim().into(),
                },
                None => Runs::Nothing("its app names no file for it"),
            }];
            row.package = Some(p.full_name.clone());
            row.publisher = p.publisher.clone();
            row
        });
        Some(rows.collect())
    }
}

/// The part of a manifest that adds to the menus.
const MENUS: &str = "FileExplorerContextMenus";

trait Tag {
    fn has_tag_name_of(&self, name: &str) -> bool;
}

impl Tag for Node<'_, '_> {
    /// By its name alone: the namespace changes with the manifest's version.
    fn has_tag_name_of(&self, name: &str) -> bool {
        self.tag_name().name() == name
    }
}

/// A class id with or without its braces, as manifests have it.
fn any_guid(s: &str) -> Option<String> {
    let s = s.trim();
    guid(s).or_else(|| guid(&format!("{{{s}}}")))
}

/// The class id in a text that holds one and something else (`-{...}`), if any.
fn spoiled(s: &str) -> Option<String> {
    let at = s.find('{')?;
    guid(s.get(at..at + 38)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classes::tests::{ID, Made, server_key};
    use crate::names::tests::Made as MadeTexts;

    const TEXTS: MadeTexts = MadeTexts(&[("a.dll", 1, "&Loaded Name")]);
    const OTHER: &str = "{11111111-2222-3333-4444-555555555555}";

    fn shell(place: &str, verb: &str) -> String {
        format!(r"Software\Classes\{place}\shell\{verb}")
    }

    fn handler(place: &str, name: &str) -> String {
        format!(r"Software\Classes\{place}\shellex\ContextMenuHandlers\{name}")
    }

    fn rows(reg: &Made) -> Vec<Row> {
        list(reg, &TEXTS, &Packages::default()).rows
    }

    fn one(reg: Made) -> Row {
        let rows = rows(&reg);
        assert_eq!(rows.len(), 1, "{rows:?}");
        rows.into_iter().next().unwrap()
    }

    #[test]
    fn a_command_is_listed_for_each_place() {
        let mut reg = Made::default();
        for (place, _) in PLACES {
            let key = shell(place, "edit");
            reg = reg.set(Root::Machine, &key, "", "&Edit here").set(
                Root::Machine,
                &format!(r"{key}\command"),
                "",
                r"C:\e.exe %1",
            );
        }
        let rows = rows(&reg);
        let mut starts: Vec<&str> = rows.iter().map(|r| r.starts.as_str()).collect();
        starts.sort_unstable();
        let mut want: Vec<&str> = PLACES.iter().map(|p| p.1).collect();
        want.sort_unstable();
        assert_eq!(starts, want);
        for row in rows {
            assert_eq!((row.name.as_str(), row.on), ("Edit here", Some(true)));
            assert_eq!(row.runs, [Runs::Command(r"C:\e.exe %1".into())]);
        }
    }

    #[test]
    fn a_commands_name_is_loaded_or_its_key() {
        let key = shell("*", "do");
        let with = |mui: &str, own: &str| {
            let reg = Made::default().set(Root::Account, &key, "", own);
            one(reg.set(Root::Account, &key, "MUIVerb", mui))
        };
        assert_eq!(with("@a.dll,-1", "own").name, "Loaded Name");
        assert_eq!(with("@gone.dll,-1", "own").name, "own");
        let row = with("@gone.dll,-1", "");
        assert_eq!(row.name, "do");
        assert!(row.notes.iter().any(|n| n.contains("couldn't be loaded")));
        assert!(row.notes.iter().any(|n| n == "Only for this account."));
    }

    #[test]
    fn a_hidden_command_is_off_and_one_for_programs_isnt_listed() {
        let key = shell("Drive", "x");
        let reg = |name| Made::default().set(Root::Machine, &key, name, "");
        assert_eq!(one(reg("LegacyDisable")).on, Some(false));
        let row = one(reg("Extended"));
        assert_eq!(row.on, Some(true));
        assert!(row.notes.iter().any(|n| n.contains("Shift")));
        assert_eq!(rows(&reg("ProgrammaticAccessOnly")), []);
        let row = one(reg("SubCommands"));
        assert_eq!(row.runs, [Runs::Nothing("opens a menu of its own")]);
    }

    /// A class that does the work comes before the command line, and can be blocked.
    #[test]
    fn a_command_done_by_a_class_shows_the_classes_file() {
        let key = shell("Folder", "x");
        let line = format!(r"{key}\command");
        let reg = Made::default()
            .set(Root::Machine, &line, "", "ignored.exe")
            .set(Root::Machine, &line, "DelegateExecute", ID)
            .set(Root::Machine, &server_key(false, ID), "", "c.dll");
        assert_eq!(rows(&reg)[0].runs, [Runs::Library("c.dll".into())]);
        let row = one(reg.set(Root::Account, BLOCKED, ID, ""));
        assert_eq!(row.on, Some(false));
    }

    #[test]
    fn a_handler_goes_by_its_key_or_its_class() {
        let class = format!(r"Software\Classes\CLSID\{ID}");
        let reg = || {
            Made::default()
                .set(Root::Machine, &class, "", "Example Menu")
                .set(Root::Machine, &server_key(false, ID), "", r"C:\m.dll")
        };
        let row = one(reg().set(Root::Machine, &handler("*", "Example"), "", ID));
        assert_eq!((row.name.as_str(), row.on), ("Example", Some(true)));
        assert_eq!(row.runs, [Runs::Library(r"C:\m.dll".into())]);
        // Named by the class id alone, in any case.
        for key in [ID.to_string(), ID.to_lowercase()] {
            let row = one(reg().set(Root::Machine, &handler("*", &key), "", ""));
            assert_eq!((row.name.as_str(), row.on), ("Example Menu", Some(true)));
        }
        let row = one(Made::default().set(Root::Machine, &handler("*", ID), "", ""));
        assert_eq!(row.name, ID);
        assert_eq!(row.runs, [Runs::Nothing("its class isn't registered")]);
    }

    #[test]
    fn a_handler_that_was_switched_off_is_told() {
        let of = |value: &str| {
            Made::default()
                .set(Root::Machine, &handler("*", "Example"), "", value)
                .set(Root::Machine, &server_key(false, ID), "", "m.dll")
        };
        let row = one(of(ID).set(Root::Machine, BLOCKED, &ID.to_lowercase(), ""));
        assert_eq!(row.on, Some(false));
        assert!(row.notes.iter().any(|n| n.contains("blocked")));
        let row = one(of(ID).set(Root::Account, BLOCKED, OTHER, ""));
        assert_eq!(row.on, Some(true), "another class is blocked");
        // Another tool's way.
        let row = one(of(&format!("-{ID}")));
        assert_eq!(row.on, Some(false));
        assert_eq!(row.runs, [Runs::Library("m.dll".into())]);
        let row = one(of("nothing"));
        assert_eq!(row.on, Some(false));
        assert_eq!(row.runs, [Runs::Nothing("names no class")]);
        // Not known, not guessed.
        let row = one(of(ID).refuse(Root::Machine, BLOCKED));
        assert_eq!(row.on, None);
    }

    /// Windows shows the account's and the computer's keys as one.
    #[test]
    fn an_entry_of_the_account_and_the_computer_is_one() {
        let key = shell("*", "x");
        let line = format!(r"{key}\command");
        let both = || {
            Made::default()
                .set(Root::Machine, &key, "", "Everyone's")
                .set(Root::Machine, &line, "", "all.exe")
                .set(Root::Account, &key.to_uppercase(), "", "Mine")
        };
        let row = one(both());
        assert_eq!((row.name.as_str(), row.on), ("Mine", Some(true)));
        assert_eq!(row.runs, [Runs::Command("all.exe".into())]);
        assert!(row.notes.iter().any(|n| n.contains("both")), "{row:?}");
        for root in [Root::Account, Root::Machine] {
            assert_eq!(
                one(both().set(root, &key, "LegacyDisable", "")).on,
                Some(false)
            );
        }
        let key = handler("Drive", "Example");
        let reg = Made::default()
            .set(Root::Account, &key, "", ID)
            .set(Root::Machine, &key, "", OTHER)
            .set(Root::Machine, &server_key(false, ID), "", "mine.dll");
        assert_eq!(one(reg).runs, [Runs::Library("mine.dll".into())]);
        // One of the two can't be read: the state isn't known.
        let row = one(both().refuse(Root::Machine, &shell("*", "x")));
        assert_eq!(row.on, None);
    }

    #[test]
    fn a_handlers_class_that_cant_be_read_is_said() {
        let class = format!(r"Software\Classes\CLSID\{ID}");
        let reg = Made::default()
            .set(Root::Machine, &handler("*", "Example"), "", ID)
            .refuse(Root::Machine, &class)
            .set(Root::Machine32, &server_key(false, ID), "", "old.dll");
        let row = one(reg);
        assert_eq!(row.runs, [Runs::Nothing("its class couldn't be read")]);
        assert!(!row.notes.iter().any(|n| n.contains("32-bit")), "{row:?}");
    }

    #[test]
    fn a_handler_for_32_bit_programs_only_says_so() {
        let reg = Made::default()
            .set(Root::Machine, &handler("Directory", "Old"), "", ID)
            .set(Root::Machine32, &server_key(false, ID), "", "old.dll");
        let row = one(reg);
        assert_eq!(row.runs, [Runs::Library("old.dll".into())]);
        assert!(row.notes.iter().any(|n| n.contains("32-bit")));
    }

    #[test]
    fn what_cant_be_read_is_named() {
        let reg = Made::default()
            .refuse(Root::Machine, r"Software\Classes\Drive\shell")
            .set(Root::Machine, &shell("*", "x"), "", "X")
            .refuse(Root::Machine, &shell("*", "x"));
        let listed = list(
            &reg,
            &TEXTS,
            &Packages {
                all: vec![],
                unread: true,
            },
        );
        assert_eq!(listed.unread, ["Drives (computer)", "Apps from the Store"]);
        assert_eq!(listed.rows[0].on, None);
        assert_eq!(
            listed.rows[0].runs,
            [Runs::Nothing("Windows didn't let it be read")]
        );
    }

    fn package(manifest: Option<String>) -> Packages {
        Packages {
            all: vec![Package {
                full_name: "Example.Paint_1.0.0.0_x64__abc".into(),
                name: "Example Paint".into(),
                publisher: Some("Example Ltd".into()),
                folder: r"C:\Program Files\WindowsApps\Example".into(),
                manifest,
            }],
            unread: false,
        }
    }

    /// As the documentation of the manifest shows it: menus under one extension, the classes'
    /// files under another.
    fn manifest(items: &str) -> Option<String> {
        let bare = &ID[1..37];
        Some(format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="urn:a" xmlns:com="urn:c" xmlns:desktop4="urn:d" xmlns:desktop5="urn:e">
 <Applications><Application Id="App"><Extensions>
  <desktop4:Extension Category="windows.fileExplorerContextMenus">
   <desktop4:FileExplorerContextMenus>{items}</desktop4:FileExplorerContextMenus>
  </desktop4:Extension>
  <com:Extension Category="windows.comServer"><com:ComServer>
   <com:SurrogateServer><com:Class Id="{bare}" Path="menu\paint.dll" ThreadingModel="STA"/></com:SurrogateServer>
   <com:ExeServer Executable="paint.exe"><com:Class Id="{other}"/></com:ExeServer>
  </com:ComServer></com:Extension>
 </Extensions></Application></Applications></Package>"#,
            other = &OTHER[1..37]
        ))
    }

    fn item(what: &str, id: &str) -> String {
        format!(
            r#"<desktop5:ItemType Type="{what}"><desktop5:Verb Id="V" Clsid="{}"/></desktop5:ItemType>"#,
            &id[1..37]
        )
    }

    #[test]
    fn a_packages_entries_come_from_its_manifest() {
        let items = [
            item("*", ID),
            item(".png", ID),
            item(".jpg", ID),
            item(r"Directory\Background", OTHER),
        ]
        .concat();
        let reg = Made::default().set(Root::Account, BLOCKED, OTHER, "");
        let rows = list(&reg, &TEXTS, &package(manifest(&items))).rows;
        let told: Vec<_> = rows
            .iter()
            .map(|r| (r.starts.as_str(), r.on, r.runs[0].text()))
            .collect();
        let dll = r"C:\Program Files\WindowsApps\Example\menu\paint.dll".to_string();
        let exe = r"C:\Program Files\WindowsApps\Example\paint.exe".to_string();
        assert_eq!(
            told,
            [
                ("Files", Some(true), dll.clone()),
                ("Inside a folder", Some(false), exe),
                ("Some kinds of files", Some(true), dll),
            ]
        );
        assert_eq!(rows[0].publisher.as_deref(), Some("Example Ltd"));
        assert!(rows[0].package.is_some());
    }

    #[test]
    fn a_package_without_menus_or_that_cant_be_read() {
        let of = |m: Option<&str>| list(&Made::default(), &TEXTS, &package(m.map(Into::into)));
        assert_eq!(of(Some("<Package/>")), Listed::default());
        assert_eq!(of(None).unread, ["Example Paint"]);
        assert_eq!(of(Some("<FileExplorerContextMenus>")).unread.len(), 1);
    }

    /// Any text in the registry is one row or none, never a panic.
    #[test]
    fn odd_texts_are_only_odd() {
        for odd in ["{", "é{é", "-{0F87369F", "@", "&", "\u{202e}", "{}{}"] {
            let reg = Made::default()
                .set(Root::Machine, &shell("*", odd), "", odd)
                .set(Root::Machine, &handler("*", odd), "", odd)
                .set(Root::Machine, &handler("Drive", odd), odd, "");
            assert_eq!(rows(&reg).len(), 3, "{odd}");
        }
    }
}
