//! Startup's scheduled tasks, services and right-click entries (#22) on this PC: what
//! `mcl-startup` asks for is answered through [`Pc`], and each entry's files are judged and looked
//! at as the Windows tab's are, by the same code.

use std::path::Path;

use mcl_startup::classes::{Data as Held, Registered, Registry, Root, Unread};
use mcl_startup::menus::{self, Packages};
use mcl_startup::names::{Resource, Texts};
use mcl_startup::own::{Behind, is_own};
use mcl_startup::{Listed, Row, Runs, services, tasks};

use super::{Details, why};
use crate::appicons::Known;
use crate::tools::plain::plain;
use crate::tools::{Data, Found, Hive, Pc, command, local_file, variables};

pub mod demo;

/// The lists beside the Windows tab's, in the order of the tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Tasks,
    Menus,
    Services,
}

/// The registry of a [`Pc`], as `mcl-startup` asks for it.
struct Asked<'a>(&'a dyn Pc);

fn hive(root: Root) -> Hive {
    match root {
        Root::Account => Hive::Account,
        Root::Machine => Hive::Machine,
        Root::Machine32 => Hive::Machine32,
    }
}

impl Registry for Asked<'_> {
    fn two_views(&self) -> bool {
        self.0.has_32_bit_view()
    }

    fn keys(&self, root: Root, key: &str) -> Result<Vec<String>, Unread> {
        self.0.keys(hive(root), key).map_err(|_| Unread)
    }

    fn values(&self, root: Root, key: &str) -> Result<Vec<(String, Held)>, Unread> {
        let values = self.0.values(hive(root), key).map_err(|_| Unread)?;
        Ok(values
            .into_iter()
            .map(|v| match v.data {
                Data::Text(t) => (v.name, Held::Text(t)),
                _ => (v.name, Held::Other),
            })
            .collect())
    }
}

/// Loads the text of that number from a file on this PC.
type Load<'a> = dyn Fn(&Path, u32) -> Option<String> + 'a;

/// The texts in files' resources. A file is loaded from only when it is on this PC.
struct InFiles<'a> {
    pc: &'a dyn Pc,
    load: &'a Load<'a>,
}

impl Texts for InFiles<'_> {
    fn load(&self, from: &Resource) -> Option<String> {
        let file = variables(&from.file, self.pc)?;
        match command::of_shortcut(&file, "", self.pc) {
            Found::File(p) => (self.load)(&p, from.id),
            _ => None,
        }
    }
}

/// What the reading of one list needs of Windows, beside [`Pc`].
pub struct Sources<'a> {
    pub pc: &'a dyn Pc,
    pub load: &'a Load<'a>,
    pub tasks: &'a dyn Fn() -> Result<tasks::Found, String>,
    pub services: &'a dyn Fn() -> Result<services::Found, String>,
    pub packages: &'a dyn Fn() -> Packages,
}

/// The rows of `which`; `Err` when Windows gives no such list.
pub fn list(which: List, from: &Sources) -> Result<Listed, String> {
    let texts = InFiles {
        pc: from.pc,
        load: from.load,
    };
    let reg = Asked(from.pc);
    let mut listed = match which {
        List::Tasks => tasks::list((from.tasks)()?, &Registered(&reg)),
        List::Services => services::list((from.services)()?, &texts),
        List::Menus => menus::list(&reg, &texts, &(from.packages)()),
    };
    for row in &mut listed.rows {
        let name = plain(&row.name);
        row.name = if name.is_empty() {
            "(no name)".into()
        } else {
            name
        };
        for s in row.notes.iter_mut().chain([&mut row.starts]) {
            *s = plain(s);
        }
    }
    for s in &mut listed.unread {
        *s = plain(s);
    }
    Ok(listed)
}

/// What an entry's files tell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Looked {
    pub details: Details,
    /// Whether it is Windows' own (or for a service: Microsoft's).
    pub own: bool,
}

fn find(runs: &Runs, pc: &dyn Pc) -> Found {
    let named = |path: &str, arguments: &str| match variables(path, pc) {
        Some(path) => command::of_shortcut(&path, arguments, pc),
        None => Found::TooLong,
    };
    match runs {
        Runs::Command(line) => command::program(line, pc),
        Runs::Program { path, arguments } => named(path, arguments),
        Runs::Library(path) => named(path.trim().trim_matches('"'), ""),
        Runs::InPackage { folder, file } => {
            match crate::appicons::inside(Path::new(folder), file) {
                Some(p) => local_file(&p, pc),
                None => Found::NoFile,
            }
        }
        Runs::Nothing(_) => Found::NoFile,
    }
}

/// What an entry hands to `runs`, its variables in place; none when that isn't known.
fn given(row: &Row, runs: &Runs, pc: &dyn Pc) -> Option<Vec<String>> {
    let arguments = match runs {
        Runs::Command(line) => command::arguments(line, pc)?,
        Runs::Program { arguments, .. } => variables(arguments, pc)?,
        _ => String::new(),
    };
    let more = row.given.as_ref()?.iter().map(|s| variables(s, pc));
    [Some(arguments)].into_iter().chain(more).collect()
}

/// The icon an entry names itself: `C:\App\app.exe,-3`, or a file alone.
fn own_icon(written: &str, pc: &dyn Pc) -> Option<(std::path::PathBuf, i32)> {
    let written = written.trim();
    let (file, index) = match written.rsplit_once(',') {
        Some((file, n)) => match n.trim().parse() {
            Ok(n) => (file, n),
            Err(_) => (written, 0),
        },
        None => (written, 0),
    };
    let file = variables(file.trim().trim_matches('"'), pc)?;
    match command::of_shortcut(&file, "", pc) {
        Found::File(p) => Some((p, index)),
        _ => None,
    }
}

/// Looks at everything `row` starts: read on the reading's thread only.
pub fn look(row: &Row, pc: &dyn Pc) -> Looked {
    let found: Vec<Found> = row.runs.iter().map(|r| find(r, pc)).collect();
    let behind: Vec<Behind> = found
        .iter()
        .zip(&row.runs)
        .map(|(f, runs)| match f {
            Found::File(p) => Behind {
                file: Some(p.to_string_lossy().into_owned()),
                company: pc.company(p).map(|c| plain(&c)).filter(|c| !c.is_empty()),
                given: given(row, runs, pc),
            },
            _ => Behind::default(),
        })
        .collect();
    let file = match found.first() {
        Some(Found::File(p)) => Some((p.clone(), 0)),
        _ => None,
    };
    let icon = row.icon.as_deref().and_then(|i| own_icon(i, pc));
    let company = behind.first().and_then(|b| b.company.clone());
    Looked {
        own: is_own(row.rule, &behind, pc.env("SystemRoot").as_deref()),
        details: Details {
            file: first_file(row),
            publisher: company.or_else(|| {
                let of_package = row.publisher.as_deref().map(plain);
                of_package.filter(|p| !p.is_empty())
            }),
            why: match row.runs.first() {
                Some(Runs::Nothing(why)) => Some(*why),
                _ => found.first().and_then(why),
            },
            icon: Known {
                name: row.name.clone(),
                files: icon.into_iter().chain(file).collect(),
                package: row.package.clone(),
                ..Known::default()
            },
        },
    }
}

/// The File column of an entry: what it starts first, and how much more there is.
pub fn first_file(row: &Row) -> String {
    let first = row.runs.first().map(|r| plain(&r.text()));
    let first = first.unwrap_or_default();
    match row.runs.len() {
        0 | 1 => first,
        n if first.is_empty() => format!("(and {} more)", n - 1),
        n => format!("{first} (and {} more)", n - 1),
    }
}

/// The account's packages with their manifests. Windows 7 has none.
#[cfg(windows)]
fn packages() -> Packages {
    use mcl_debloat::apps::NoList;
    use mcl_startup::menus::Package;
    let found = match crate::win32::apps::packages() {
        Ok(found) => found,
        Err(NoList::NoStore) => return Packages::default(),
        Err(NoList::Failed(e)) => {
            tracing::warn!("Startup: no list of packages: {e}");
            return Packages {
                all: Vec::new(),
                unread: true,
            };
        }
    };
    let all = found.packages.into_iter().filter_map(|p| {
        let folder = p.folder?;
        let manifest = crate::appicons::Root::new(&folder)
            .and_then(|root| root.manifest(&folder.join("AppxManifest.xml")));
        Some(Package {
            name: p.display_name.unwrap_or(p.name),
            full_name: p.full_name,
            publisher: p.publisher,
            folder: folder.to_string_lossy().into_owned(),
            manifest,
        })
    });
    Packages {
        all: all.collect(),
        unread: found.unread > 0,
    }
}

/// A key's values as Windows shows them in its one list of classes, for the test machines.
#[cfg(all(windows, test))]
pub fn merged(pc: &dyn Pc, key: &str) -> Result<mcl_startup::classes::Values, Unread> {
    mcl_startup::classes::Values::merged(&Asked(pc), key)
}

/// `which` on this PC.
#[cfg(windows)]
pub fn here(which: List) -> Result<Listed, String> {
    use crate::win32::{programs::ThisPc, startup_tabs as win};
    let from = Sources {
        pc: &ThisPc,
        load: &win::resource_text,
        tasks: &win::tasks,
        services: &win::services,
        packages: &packages,
    };
    list(which, &from)
}

/// Every row of this PC as a line of text, for the tests on machines that are nobody's PC.
#[cfg(all(windows, test))]
pub fn everything() -> Vec<(&'static str, Vec<String>)> {
    let line = |row: &Row| {
        let looked = look(row, &crate::win32::programs::ThisPc);
        let d = looked.details;
        format!(
            "{:?}\t{}\t{}\t{}\t{}\t{:?}\town: {}",
            row.on,
            row.name,
            row.starts,
            d.publisher.unwrap_or_default(),
            d.file,
            d.why,
            looked.own
        )
    };
    [
        ("tasks", List::Tasks),
        ("menus", List::Menus),
        ("services", List::Services),
    ]
    .into_iter()
    .map(|(name, which)| (name, here(which).unwrap().rows.iter().map(line).collect()))
    .collect()
}

#[cfg(test)]
mod tests;
