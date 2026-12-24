//! Whether a package holds its app's program, or is only its entry in Windows (Microsoft Edge's, and
//! those of programs whose setup adds a package for a menu or a notification): the program has a setup
//! of its own then, and stays when the package goes. Told from the package's manifest and the files
//! beside it.

use std::path::Path;

use mcl_debloat::apps::Program;

use crate::appicons::{Root, attribute, inside};

/// Where the program of the package in `folder` is.
pub fn of(folder: Option<&Path>) -> Program {
    let read = |f: &Path| Root::new(f)?.manifest(&f.join("AppxManifest.xml"));
    match folder.and_then(|f| Some((f, read(f)?))) {
        Some((folder, xml)) => told(folder, &xml),
        None => Program::Unread,
    }
}

fn told(folder: &Path, xml: &str) -> Program {
    // Such a package may name programs outside it.
    if external(xml) {
        return Program::Elsewhere;
    }
    let programs = programs(xml);
    if programs.is_empty() {
        return Program::Here;
    }
    let mut unread = false;
    for p in &programs {
        match inside(folder, p).map(|p| p.try_exists()) {
            Some(Ok(true)) => return Program::Here,
            Some(Ok(false)) => {}
            Some(Err(_)) | None => unread = true,
        }
    }
    match unread {
        true => Program::Unread,
        false => Program::Elsewhere,
    }
}

/// Whether the manifest allows the app's files to be outside the package (`AllowExternalContent`,
/// Microsoft: "Grant package identity by packaging with external location").
fn external(xml: &str) -> bool {
    let mut after = xml.split("AllowExternalContent>").skip(1);
    after.any(|s| s.trim_start().starts_with("true"))
}

/// The programs a package's manifest starts: each `Application`'s `Executable`. None for a web app,
/// which names no program.
fn programs(xml: &str) -> Vec<String> {
    let mut found = Vec::new();
    for tag in xml.split("<Application").skip(1) {
        // Not `<Applications>`; the name may end at a line's end.
        if !tag.starts_with(char::is_whitespace) {
            continue;
        }
        let tag = tag.split('>').next().unwrap_or_default();
        if let Some(p) = attribute(tag, "Executable") {
            found.push(p.trim().to_owned());
        }
    }
    found.retain(|p| !p.is_empty());
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Edge's package holds its entry and pictures; the program is under Program Files.
    #[test]
    fn a_package_without_its_program_is_only_an_entry() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let folder = PathBuf::from(folder.to_string_lossy().trim_start_matches(r"\\?\"));
        let with = |head: &str, apps: &str| {
            let xml = format!("<Package>{head}<Applications>{apps}</Applications></Package>");
            std::fs::write(folder.join("AppxManifest.xml"), xml).unwrap();
            of(Some(&folder))
        };
        let browser = r#"<Application Id="App" Executable="browser.exe" EntryPoint="X">"#;
        assert_eq!(with("", browser), Program::Elsewhere);
        let lines = "<Application\r\n  Id=\"App\"\r\n  Executable=\"browser.exe\">";
        assert_eq!(with("", lines), Program::Elsewhere);
        std::fs::write(folder.join("browser.exe"), [0; 10]).unwrap();
        assert_eq!(with("", browser), Program::Here);
        // One of two is there.
        let two = r#"<Application Id="A" Executable="a.exe"/><Application Id="B" Executable="browser.exe"/>"#;
        assert_eq!(with("", two), Program::Here);
        // A web app or a codec names none.
        let web = r#"<Application Id="A" StartPage="https://example.com/">"#;
        assert_eq!(with("", web), Program::Here);
        assert_eq!(with("", ""), Program::Here);
        // A path out of the folder isn't looked at, so nothing is known of it.
        let out = r#"<Application Id="A" Executable="..\none.exe">"#;
        assert_eq!(with("", out), Program::Unread);
        // Its files may be elsewhere, whatever is here.
        let head = |says: &str| {
            let name = "uap10:AllowExternalContent";
            format!("<Properties><{name}>{says}</{name}></Properties>")
        };
        assert_eq!(with(&head("true"), browser), Program::Elsewhere);
        assert_eq!(with(&head("false"), browser), Program::Here);
    }

    #[test]
    fn a_package_that_cant_be_read_says_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(of(Some(dir.path())), Program::Unread);
        assert_eq!(of(None), Program::Unread);
    }
}
