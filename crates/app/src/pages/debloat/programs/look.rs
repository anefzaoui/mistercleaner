//! What the registry says of the programs on this tab, as plain facts. Only reads. It asks a
//! [`Pc`], so a test gives a made-up one.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use mcl_debloat::programs::{Cloud, Facts, OneDrive, Program, Scope, Which, office_name};

use crate::tools::{Data, Hive, Pc, Value, local_dir, variables};

const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
/// Edge's updater keeps a key for each of its products, with the version in `pv`.
const CLIENTS: &str = r"SOFTWARE\Microsoft\EdgeUpdate\Clients";
const EDGE: &str = "{56EB18F8-B008-4CBD-B6D2-8C97FE7E9062}";
const WEBVIEW2: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
/// Copilot, where Edge's updater installed it (Microsoft's update policies name the id).
const COPILOT: &str = "{C50565E9-CCCF-44B4-BA15-5AC5C6569197}";
const EDGE_POLICY: &str = r"SOFTWARE\Policies\Microsoft\EdgeUpdate";
/// `EDGE_POLICY`'s number that keeps people from uninstalling Edge.
const KEPT: u32 = 3;
/// The region chosen when the PC was set up. Microsoft describes the region, not this place for it.
const REGION: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Control Panel\DeviceRegion";
const HTTPS: &str =
    r"SOFTWARE\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice";
const BROWSERS: &str = r"SOFTWARE\Clients\StartMenuInternet";
const ACCOUNTS: &str = r"SOFTWARE\Microsoft\OneDrive\Accounts";
const FOLDERS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders";

/// The programs, and where they are, for measuring them.
#[derive(Clone, Default)]
pub struct Read {
    pub facts: Arc<Facts>,
    /// The folder of each program without a size, in the order of `facts.programs`.
    pub folders: Vec<Option<PathBuf>>,
    /// OneDrive's own folders, to count what is only in the cloud.
    pub cloud: Vec<PathBuf>,
    /// One of them couldn't be reached: a count isn't whole.
    pub cloud_missed: bool,
}

/// Windows' build number; 0 when it can't be read.
pub fn build(pc: &dyn Pc) -> u32 {
    let values = pc.values(
        Hive::Machine,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
    );
    let text = text(&values.unwrap_or_default(), "CurrentBuildNumber");
    text.and_then(|t| t.parse().ok()).unwrap_or(0)
}

fn data<'a>(values: &'a [Value], name: &str) -> Option<&'a Data> {
    let own = values.iter().find(|v| v.name.eq_ignore_ascii_case(name));
    own.map(|v| &v.data)
}

fn text(values: &[Value], name: &str) -> Option<String> {
    match data(values, name)? {
        Data::Text(t) if !t.trim().is_empty() => Some(t.trim().to_owned()),
        _ => None,
    }
}

pub fn number(values: &[Value], name: &str) -> Option<u32> {
    match data(values, name)? {
        Data::Number(n) => Some(*n),
        _ => None,
    }
}

/// Whether Edge's updater has installed Copilot for the PC or this account; none when a place
/// couldn't be read and no other says yes.
pub fn updated_copilot(pc: &dyn Pc) -> Option<bool> {
    let mut hives = vec![Hive::Machine, Hive::Account];
    if pc.has_32_bit_view() {
        hives.push(Hive::Machine32);
    }
    let mut unread = false;
    for hive in hives {
        match pc.values(hive, &format!(r"{CLIENTS}\{COPILOT}")) {
            Ok(own) if version(&own).is_some() => return Some(true),
            Ok(_) => {}
            Err(why) => {
                tracing::warn!("Debloat: Copilot couldn't be looked for everywhere: {why}");
                unread = true;
            }
        }
    }
    (!unread).then_some(false)
}

/// The version Edge's updater keeps for a product; an empty one isn't installed.
fn version(client: &[Value]) -> Option<String> {
    text(client, "pv").filter(|v| v != "0.0.0.0")
}

/// The program files that run when a program does; none for one that never runs by itself.
fn files(which: Which) -> &'static [&'static str] {
    match which {
        Which::Edge => &["msedge.exe"],
        Which::WebView2 => &["msedgewebview2.exe"],
        Which::OneDrive => &["OneDrive.exe"],
        // The new Teams is ms-teams.exe.
        Which::Teams => &["Teams.exe"],
        Which::TeamsInstaller => &[],
        Which::Office => &[
            "WINWORD.EXE",
            "EXCEL.EXE",
            "POWERPNT.EXE",
            "OUTLOOK.EXE",
            "ONENOTE.EXE",
            "MSACCESS.EXE",
            "MSPUB.EXE",
        ],
    }
}

struct Look<'a> {
    pc: &'a dyn Pc,
    /// The names of the program files that run now; none: Windows didn't say.
    running: Option<&'a [String]>,
    found: Vec<(Program, Option<PathBuf>)>,
    unread: Vec<Which>,
}

impl Look<'_> {
    fn failed(&mut self, which: Which, why: &str) {
        tracing::warn!("Debloat: {which:?} couldn't be looked for everywhere: {why}");
        if !self.unread.contains(&which) {
            self.unread.push(which);
        }
    }

    fn values(&mut self, which: Which, hive: Hive, key: &str) -> Vec<Value> {
        self.pc.values(hive, key).unwrap_or_else(|why| {
            self.failed(which, &why);
            Vec::new()
        })
    }

    fn hives(&self, scope: Scope) -> &'static [Hive] {
        match scope {
            Scope::Account => &[Hive::Account],
            Scope::Pc if self.pc.has_32_bit_view() => &[Hive::Machine32, Hive::Machine],
            Scope::Pc => &[Hive::Machine],
        }
    }

    fn runs(&self, which: Which) -> Option<bool> {
        let own = files(which);
        if own.is_empty() {
            return Some(false);
        }
        let running = self.running?;
        let is = |r: &String| own.iter().any(|o| o.eq_ignore_ascii_case(r));
        Some(running.iter().any(is))
    }

    /// Keeps a program with its uninstall entry's values, which may be none.
    fn keep(&mut self, which: Which, scope: Scope, version: Option<String>, entry: &[Value]) {
        let name = text(entry, "DisplayName").unwrap_or_else(|| which.label().to_owned());
        // In KB, as every uninstall entry has it.
        let size = number(entry, "EstimatedSize").filter(|kb| *kb > 0);
        let size = size.map(|kb| u64::from(kb) * 1024);
        let folder = match size {
            Some(_) => None,
            None => text(entry, "InstallLocation").and_then(|at| self.folder(&at)),
        };
        let program = Program {
            which,
            name: match which {
                Which::Office => office_name(&name).to_owned(),
                _ => name,
            },
            scope,
            version: version.or_else(|| text(entry, "DisplayVersion")),
            size,
            running: self.runs(which),
            uninstaller: text(entry, "UninstallString").is_some(),
            no_remove: number(entry, "NoRemove") == Some(1),
            icon: text(entry, "DisplayIcon"),
        };
        self.found.push((program, folder));
    }

    /// A program's folder, to be measured: on this PC, and never a drive or a folder that holds
    /// other programs too (`C:\Program Files`).
    fn folder(&self, at: &str) -> Option<PathBuf> {
        let at = variables(at.trim_matches('"'), self.pc)?;
        let dir = local_dir(Path::new(&at), self.pc)?;
        // The drive, its root and two names.
        (dir.components().count() >= 4).then_some(dir)
    }

    /// Looks for a program by its uninstall entries' keys and its updater's id.
    fn find(&mut self, which: Which, entries: &[&str], client: Option<&str>) {
        for scope in [Scope::Pc, Scope::Account] {
            let (mut entry, mut found) = (Vec::new(), None);
            for &hive in self.hives(scope) {
                for name in entries {
                    if entry.is_empty() {
                        entry = self.values(which, hive, &format!(r"{UNINSTALL}\{name}"));
                    }
                }
                if let Some(id) = client.filter(|_| found.is_none()) {
                    let own = self.values(which, hive, &format!(r"{CLIENTS}\{id}"));
                    found = version(&own);
                }
            }
            if !entry.is_empty() || found.is_some() {
                self.keep(which, scope, found, &entry);
            }
        }
    }

    /// Office's products: each language of each has an uninstall entry that starts Click-to-Run.
    fn office(&mut self) {
        for &hive in self.hives(Scope::Pc) {
            let keys = match self.pc.keys(hive, UNINSTALL) {
                Ok(keys) => keys,
                Err(why) => {
                    self.failed(Which::Office, &why);
                    continue;
                }
            };
            for key in keys {
                let entry = self.values(Which::Office, hive, &format!(r"{UNINSTALL}\{key}"));
                let command = text(&entry, "UninstallString").unwrap_or_default();
                let command = command.to_lowercase();
                if !command.contains("officeclicktorun.exe")
                    || !command.contains("productstoremove=")
                {
                    continue;
                }
                let name = text(&entry, "DisplayName").unwrap_or_default();
                let mut others = self.found.iter().filter(|(p, _)| p.which == Which::Office);
                if !others.any(|(p, _)| p.name == office_name(&name)) {
                    self.keep(Which::Office, Scope::Pc, None, &entry);
                }
            }
        }
    }
}

/// Whether this account has signed in to OneDrive, and its folders. No address is read.
fn accounts(pc: &dyn Pc) -> Result<Vec<String>, String> {
    let mut folders = Vec::new();
    for key in pc.keys(Hive::Account, ACCOUNTS)? {
        let values = pc.values(Hive::Account, &format!(r"{ACCOUNTS}\{key}"))?;
        folders.extend(text(&values, "UserFolder"));
    }
    Ok(folders)
}

/// The account's folders that lie in one of OneDrive's.
fn inside(pc: &dyn Pc, cloud: &[String]) -> Vec<&'static str> {
    let values = pc.values(Hive::Account, FOLDERS).unwrap_or_default();
    let cloud: Vec<String> = cloud
        .iter()
        .map(|c| format!(r"{}\", c.trim_end_matches('\\').to_lowercase()))
        .collect();
    let own = [
        ("Desktop", "Desktop"),
        ("Personal", "Documents"),
        ("My Pictures", "Pictures"),
    ];
    let within = |value: &str| {
        let at = text(&values, value).and_then(|t| variables(&t, pc));
        at.is_some_and(|at| cloud.iter().any(|c| at.to_lowercase().starts_with(c)))
    };
    let own = own.into_iter().filter(|(value, _)| within(value));
    own.map(|(_, name)| name).collect()
}

/// Whether a browser that isn't Microsoft's is installed.
fn other_browser(pc: &dyn Pc) -> Option<bool> {
    let mut hives = vec![Hive::Machine, Hive::Account];
    if pc.has_32_bit_view() {
        hives.push(Hive::Machine32);
    }
    let mut any = false;
    for hive in hives {
        let keys = pc.keys(hive, BROWSERS).ok()?;
        any |= keys.iter().any(|k| {
            let k = k.to_lowercase();
            !k.starts_with("microsoft edge") && k != "iexplore.exe"
        });
    }
    Some(any)
}

/// Everything the registry says for this tab.
pub fn read(pc: &dyn Pc, running: Option<&[String]>) -> Read {
    let mut look = Look {
        pc,
        running,
        found: Vec::new(),
        unread: Vec::new(),
    };
    look.find(Which::Edge, &["Microsoft Edge"], Some(EDGE));
    look.find(Which::WebView2, &["Microsoft EdgeWebView"], Some(WEBVIEW2));
    look.find(Which::OneDrive, &["OneDriveSetup.exe"], None);
    look.find(Which::Teams, &["Teams"], None);
    let installer = [
        "{731F6BAA-A986-45A4-8936-7C3AAAAA760B}",
        "{39AF0813-FA7B-4860-ADBE-93B9B214B914}",
    ];
    look.find(Which::TeamsInstaller, &installer, None);
    look.office();
    let Look { found, unread, .. } = look;

    let signed = accounts(pc);
    if let Err(why) = &signed {
        tracing::warn!("Debloat: OneDrive's accounts couldn't be read: {why}");
    }
    let signed_in = signed.as_ref().ok().map(|f| !f.is_empty());
    let cloud = signed.unwrap_or_default();
    let reached: Vec<PathBuf> = cloud
        .iter()
        .filter_map(|at| local_dir(Path::new(at), pc))
        .collect();
    let machine = |key: &str| pc.values(Hive::Machine, key);
    let held = |values: Vec<Value>| number(&values, &format!("Uninstall{EDGE}")) == Some(KEPT);
    let choice = pc.values(Hive::Account, HTTPS).unwrap_or_default();
    let (programs, folders) = found.into_iter().unzip();
    Read {
        facts: Arc::new(Facts {
            build: build(pc),
            region: machine(REGION)
                .ok()
                .and_then(|v| number(&v, "DeviceRegion")),
            programs,
            unread,
            edge_held: machine(EDGE_POLICY).ok().map(held),
            edge_default: text(&choice, "ProgId").map(|id| id.starts_with("MSEdge")),
            other_browser: other_browser(pc),
            onedrive: OneDrive {
                signed_in,
                cloud: if reached.is_empty() {
                    Cloud::Unread
                } else {
                    Cloud::Counting
                },
                folders: inside(pc, &cloud),
            },
        }),
        folders,
        cloud_missed: reached.len() < cloud.len(),
        cloud: reached,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::fake::FakePc;
    use mcl_debloat::programs::{Removal, State, removal};

    fn entry(hive: Hive, key: &str, name: &str, command: &str) -> FakePc {
        with(FakePc::new(), hive, key, name, command)
    }

    fn with(pc: FakePc, hive: Hive, key: &str, name: &str, command: &str) -> FakePc {
        let key = format!(r"{UNINSTALL}\{key}");
        pc.text(hive, &key, "DisplayName", name)
            .text(hive, &key, "UninstallString", command)
    }

    fn state(read: &Read, which: Which) -> State {
        let rows = read.facts.rows();
        rows.iter().find(|r| r.which == which).unwrap().state
    }

    #[test]
    fn an_empty_pc_has_none_of_them() {
        let read = read(&FakePc::new(), Some(&[]));
        for which in Which::ALL {
            assert_eq!(state(&read, which), State::NotFound, "{which:?}");
        }
        assert_eq!(read.facts.onedrive.signed_in, Some(false));
        assert_eq!(read.facts.edge_held, Some(false));
    }

    #[test]
    fn edge_is_read_with_its_version_and_region() {
        let key = format!(r"{UNINSTALL}\Microsoft Edge");
        let app = r"C:\Program Files (x86)\Microsoft\Edge\Application";
        let nt = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let pc = entry(
            Hive::Machine32,
            "Microsoft Edge",
            "Microsoft Edge",
            r#""C:\setup.exe" --uninstall"#,
        )
        .text(Hive::Machine32, &key, "InstallLocation", app)
        .dir(app)
        .text(
            Hive::Machine32,
            &format!(r"{CLIENTS}\{EDGE}"),
            "pv",
            "143.0.1.2",
        )
        .text(Hive::Machine, nt, "CurrentBuildNumber", "26100")
        .value(Hive::Machine, REGION, "DeviceRegion", Data::Number(84));
        let running = ["MSEDGE.exe".to_owned()];
        let read = read(&pc, Some(&running));
        let edge = &read.facts.programs[0];
        assert_eq!(edge.version.as_deref(), Some("143.0.1.2"));
        assert_eq!((edge.scope, edge.running), (Scope::Pc, Some(true)));
        assert_eq!(read.folders[0].as_deref(), Some(Path::new(app)));
        assert_eq!((read.facts.build, read.facts.region), (26100, Some(84)));
        let row = &read.facts.rows()[0];
        assert!(matches!(removal(row, &read.facts), Removal::Offered(_)));
        // The policy that keeps it.
        let name = format!("Uninstall{}", EDGE.to_lowercase());
        let pc = pc.value(Hive::Machine, EDGE_POLICY, &name, Data::Number(3));
        assert_eq!(super::read(&pc, None).facts.edge_held, Some(true));
    }

    #[test]
    fn an_updaters_empty_version_is_no_program() {
        let key = format!(r"{CLIENTS}\{WEBVIEW2}");
        let pc = FakePc::new().text(Hive::Machine32, &key, "pv", "0.0.0.0");
        assert_eq!(state(&read(&pc, None), Which::WebView2), State::NotFound);
        let pc = FakePc::new().text(Hive::Account, &key, "pv", "143.0.1.2");
        let read = read(&pc, None);
        assert_eq!(read.facts.programs[0].scope, Scope::Account);
        assert_eq!(read.facts.programs[0].running, None);
    }

    #[test]
    fn copilot_is_found_where_edges_updater_keeps_it() {
        let key = format!(r"{CLIENTS}\{COPILOT}");
        assert_eq!(updated_copilot(&FakePc::new()), Some(false));
        for hive in [Hive::Machine, Hive::Machine32, Hive::Account] {
            let pc = FakePc::new().text(hive, &key, "pv", "143.0.1.2");
            assert_eq!(updated_copilot(&pc), Some(true), "{hive:?}");
        }
        let pc = FakePc::new().refuse(Hive::Account, &key);
        assert_eq!(updated_copilot(&pc), None);
    }

    #[test]
    fn a_key_that_cant_be_read_is_not_known() {
        let pc = FakePc::new().refuse(Hive::Account, &format!(r"{UNINSTALL}\Teams"));
        let read = read(&pc, Some(&[]));
        assert_eq!(state(&read, Which::Teams), State::NotKnown);
        assert_eq!(state(&read, Which::OneDrive), State::NotFound);
    }

    #[test]
    fn onedrive_tells_its_sign_in_and_the_folders_in_it() {
        let cloud = r"C:\Users\someone\OneDrive";
        let personal = format!(r"{ACCOUNTS}\Personal");
        let pc = entry(
            Hive::Account,
            "OneDriveSetup.exe",
            "Microsoft OneDrive",
            r"C:\x\OneDriveSetup.exe /uninstall",
        )
        .text(Hive::Account, &personal, "UserFolder", cloud)
        .text(Hive::Account, &personal, "UserEmail", "someone@example.com")
        .dir(cloud)
        .variable("USERPROFILE", r"C:\Users\someone")
        .text(
            Hive::Account,
            FOLDERS,
            "Desktop",
            r"%USERPROFILE%\OneDrive\Desktop",
        )
        .text(
            Hive::Account,
            FOLDERS,
            "Personal",
            r"%USERPROFILE%\OneDrive2\Documents",
        );
        let read = read(&pc, Some(&[]));
        let o = &read.facts.onedrive;
        assert_eq!(o.signed_in, Some(true));
        assert_eq!(o.folders, ["Desktop"]);
        assert_eq!(read.cloud, [PathBuf::from(cloud)]);
        assert_eq!((o.cloud, read.cloud_missed), (Cloud::Counting, false));
        // A second folder that Windows doesn't let anyone look at.
        let work = r"C:\Users\someone\OneDrive - Work";
        let key = format!(r"{ACCOUNTS}\Business1");
        let pc = pc
            .text(Hive::Account, &key, "UserFolder", work)
            .denied(work);
        assert!(super::read(&pc, None).cloud_missed);
        assert!(!format!("{:?}", read.facts).contains("example.com"));
    }

    #[test]
    fn office_has_a_row_for_each_product_not_for_each_language() {
        let click = |product: &str| {
            format!(
                r#""C:\Program Files\Common Files\Microsoft Shared\ClickToRun\OfficeClickToRun.exe" scenario=install scenariosubtype=ARP sourcetype=None productstoremove={product}.16_en-us_x-none"#
            )
        };
        let mut pc = FakePc::new();
        for (key, name, product) in [
            ("A - en-us", "Microsoft 365 - en-us", "O365HomePremRetail"),
            ("A - fr-fr", "Microsoft 365 - fr-fr", "O365HomePremRetail"),
            (
                "B - en-us",
                "Microsoft OneNote - en-us",
                "OneNoteFreeRetail",
            ),
        ] {
            pc = with(pc, Hive::Machine, key, name, &click(product));
        }
        // An Office that was installed another way isn't one of these.
        pc = with(
            pc,
            Hive::Machine,
            "Office14",
            "Microsoft Office 2010",
            "setup.exe",
        );
        let read = read(&pc, Some(&[]));
        let mut names: Vec<&str> = (read.facts.programs.iter())
            .map(|p| p.name.as_str())
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["Microsoft 365", "Microsoft OneNote"]);
    }

    #[test]
    fn a_folder_that_holds_other_programs_is_never_measured() {
        let pc = FakePc::new().dir(r"C:\Program Files\Made\App");
        let look = Look {
            pc: &pc,
            running: None,
            found: Vec::new(),
            unread: Vec::new(),
        };
        assert_eq!(look.folder(r"C:\"), None);
        assert_eq!(look.folder(r"C:\Program Files"), None);
        assert_eq!(look.folder(r"C:\Program Files\Gone\App"), None);
        assert!(look.folder(r"C:\Program Files\Made").is_some());
    }

    #[test]
    fn the_last_browser_is_told_from_one_of_several() {
        let key = |name: &str| format!(r"{BROWSERS}\{name}");
        let pc = FakePc::new()
            .text(Hive::Machine, &key("Microsoft Edge"), "", "x")
            .text(Hive::Machine, &key("IEXPLORE.EXE"), "", "x")
            .text(Hive::Account, HTTPS, "ProgId", "MSEdgeHTM");
        let read = read(&pc, None);
        assert_eq!(read.facts.other_browser, Some(false));
        assert_eq!(read.facts.edge_default, Some(true));
        let pc = pc.text(Hive::Account, &key("Firefox-1"), "", "x");
        assert_eq!(super::read(&pc, None).facts.other_browser, Some(true));
    }
}
