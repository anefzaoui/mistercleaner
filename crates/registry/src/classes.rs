//! Class registrations (COM, ActiveX) and type libraries whose files are gone. Any program can ask
//! for them by their number, so they are listed and never ticked ([`Doubt::Shared`]). An entry
//! stays off the list as soon as anything in it leads somewhere or isn't known to be harmless.

use mcl_changes::{RegKey, RegRoot, RegTree, RegValue};

use crate::proof::{Judge, Named};
use crate::rules::{CLASSES, Found, is_guid, value_of};
use crate::text::{text, unquoted};
use crate::{Doubt, Pc, Unread};

/// The keys of a class that name the file it is made by. Each that is there has to be gone.
const LIBRARIES: [&str; 2] = ["inprocserver32", "inprochandler32"];
const PROGRAM: &str = "localserver32";

/// The keys of a class that only describe it (Microsoft: "CLSID Key"). With any other the class
/// may still do something without its file: `TreatAs` and `AutoConvertTo` lead to another class,
/// `Instance` and `ShellFolder` make a folder of it, `LocalServer` is a 16-bit program.
const DETAILS: [&str; 17] = [
    "auxusertype",
    "control",
    "dataformats",
    "defaulticon",
    "implemented categories",
    "insertable",
    "interface",
    "miscstatus",
    "printable",
    "progid",
    "programmable",
    "required categories",
    "toolboxbitmap32",
    "typelib",
    "verb",
    "version",
    "versionindependentprogid",
];

/// Why an entry isn't listed at all by the checks here and in `files.rs`: a short name, a place of
/// Windows' or Microsoft's own, another drive.
pub(crate) fn is_left_out(doubt: Option<Doubt>) -> bool {
    matches!(
        doubt,
        Some(Doubt::OddPath | Doubt::Windows | Doubt::OtherDrive)
    )
}

/// Every value of a key and of all keys under it.
fn all_values(tree: &RegTree) -> Vec<&mcl_changes::NamedValue> {
    let under = tree.subkeys.iter().flat_map(all_values);
    tree.values.iter().chain(under).collect()
}

/// Whether nothing in an entry with these `named` texts leads somewhere, or can be another's.
fn leads_nowhere(named: &[Named], judge: &Judge) -> bool {
    let doubt = judge.decide(named, None, &[]);
    doubt.is_ok_and(|doubt| !is_left_out(doubt))
}

/// A class whose every server is gone, and which nothing else can stand in for.
pub(crate) fn class(key: &RegKey, tree: &RegTree, judge: &Judge) -> Result<Option<Found>, Unread> {
    if !is_guid(key.path.rsplit('\\').next().unwrap_or_default()) {
        return Ok(None);
    }
    let mut shown = None;
    for part in &tree.subkeys {
        let name = part.name.to_lowercase();
        let library = LIBRARIES.contains(&name.as_str());
        if !library && name != PROGRAM {
            if DETAILS.contains(&name.as_str()) {
                continue;
            }
            return Ok(None);
        }
        let Some(server) = value_of(part, "").and_then(text) else {
            return Ok(None);
        };
        let gone = if library {
            // Windows adds the ending where it isn't written.
            let path = unquoted(&server);
            judge.missing(path) && judge.missing(&format!("{path}.dll"))
        } else {
            judge.starts_nothing(&server)
        };
        if !gone {
            return Ok(None);
        }
        shown.get_or_insert(server);
    }
    let Some(shown) = shown else {
        return Ok(None);
    };
    let values = all_values(tree);
    // Windows Installer writes a list beside the path, and puts the file back when it is asked for.
    if values.iter().any(|v| v.value.kind == RegValue::MULTI_SZ) {
        return Ok(None);
    }
    let named: Vec<Named> = values.into_iter().map(Named::value).collect();
    if !leads_nowhere(&named, judge) || runs_elsewhere(tree, judge.pc)? {
        return Ok(None);
    }
    Ok(Some((shown, Some(Doubt::Shared))))
}

/// Whether the class can be made by a service or on another computer, as its AppID may say.
fn runs_elsewhere(tree: &RegTree, pc: &dyn Pc) -> Result<bool, Unread> {
    let Some(id) = value_of(tree, "AppID") else {
        return Ok(false);
    };
    let Some(id) = text(id).filter(|id| is_guid(id)) else {
        return Ok(true);
    };
    for root in [RegRoot::CurrentUser, RegRoot::LocalMachine] {
        // Both views share this key.
        let app = RegKey::new(root, CLASSES).child("AppID").child(&id);
        let values = pc.values(&app)?;
        if values.odd > 0 || values.cut {
            return Err(Unread);
        }
        let elsewhere = ["LocalService", "RemoteServerName"];
        if values
            .items
            .iter()
            .any(|v| elsewhere.iter().any(|e| v.name.eq_ignore_ascii_case(e)))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A type library with no file left, in any version, language and kind of program.
pub(crate) fn type_library(key: &RegKey, tree: &RegTree, judge: &Judge) -> Option<Found> {
    if !is_guid(key.path.rsplit('\\').next().unwrap_or_default()) {
        return None;
    }
    let mut files = Vec::new();
    for version in &tree.subkeys {
        let before = files.len();
        // .NET programs use such an assembly instead of the file.
        let interop = |name: &str| name.to_lowercase().starts_with("primaryinterop");
        if version.values.iter().any(|v| interop(&v.name)) {
            return None;
        }
        for part in &version.subkeys {
            if ["flags", "helpdir"].contains(&part.name.to_lowercase().as_str()) {
                continue;
            }
            // A language's number.
            u32::from_str_radix(&part.name, 16).ok()?;
            for system in &part.subkeys {
                let name = system.name.to_lowercase();
                if !["win16", "win32", "win64"].contains(&name.as_str()) {
                    return None;
                }
                files.push(library_file(&text(value_of(system, "")?)?).to_owned());
            }
        }
        if files.len() == before {
            return None;
        }
    }
    let shown = files.first()?.clone();
    // The files as they are, and everything else the entry says (its help folder).
    let named = files.iter().map(|file| Named::path(file));
    let named: Vec<Named> = named
        .chain(all_values(tree).into_iter().map(Named::value))
        .collect();
    leads_nowhere(&named, judge).then_some((shown, Some(Doubt::Shared)))
}

/// The file of a type library's path: `C:\A\a.dll\3` is the third library in `a.dll`.
fn library_file(path: &str) -> &str {
    let path = unquoted(path);
    match path.rsplit_once('\\') {
        Some((file, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => file,
        _ => path,
    }
}

#[cfg(test)]
mod tests;
