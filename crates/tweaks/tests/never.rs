//! What no tweak ever turns off (data/never.tsv): security, updates, the basics of the network, the
//! sign-in, what the rest of Windows stands on, backups, and the protection of children. The
//! reader refuses the protections it knows by itself (src/guarded.rs); this holds every data file
//! to the longer list.

use mcl_tweaks::{Catalog, Kind, What, read};

const NEVER: &str = include_str!("../data/never.tsv");

/// The values of a service's own key that decide whether it runs.
const RUNS: &[&str] = &["start", "delayedautostart", "imagepath", "dependonservice"];

/// The list, in small letters: service or task, why, name.
fn never() -> Vec<(&'static str, &'static str, String)> {
    NEVER
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let cells: Vec<&str> = l.split('\t').collect();
            let [kind @ ("service" | "task"), why, name] = cells[..] else {
                panic!("not a line of the list: {l:?}")
            };
            (kind, why, name.to_lowercase())
        })
        .collect()
}

fn why_not_service(name: &str) -> Option<&'static str> {
    let name = name.to_lowercase();
    never()
        .into_iter()
        .find(|(kind, _, n)| *kind == "service" && *n == name)
        .map(|(_, why, _)| why)
}

fn why_not_task(path: &str) -> Option<&'static str> {
    let path = path.to_lowercase();
    never()
        .into_iter()
        .find(|(kind, _, n)| {
            *kind == "task" && (*n == path || (n.ends_with('\\') && path.starts_with(n.as_str())))
        })
        .map(|(_, why, _)| why)
}

/// The service a registry key belongs to, if it is a service's own key.
fn service_of_key(path: &str) -> Option<String> {
    let path = path.to_lowercase();
    let rest = path.strip_prefix("system\\")?;
    let (set, rest) = rest.split_once('\\')?;
    let service = rest.strip_prefix("services\\")?;
    (set.ends_with("controlset") || set.starts_with("controlset"))
        .then(|| service.to_owned())
        .filter(|s| !s.contains('\\'))
}

/// Every step of a tweak that touches something on the list. A protection is only turned back on.
fn refused(catalog: &Catalog) -> Vec<String> {
    let mut out = Vec::new();
    for t in catalog.tweaks.iter().filter(|t| t.kind != Kind::Protection) {
        for step in &t.steps {
            let (what, why) = match &step.what {
                What::Service { name, .. } => (name.clone(), why_not_service(name)),
                What::Task { path, .. } => (path.clone(), why_not_task(path)),
                What::Value { place, .. } => (
                    place.to_string(),
                    service_of_key(&place.key.path)
                        .filter(|_| RUNS.contains(&place.name.to_lowercase().as_str()))
                        .and_then(|s| why_not_service(&s)),
                ),
            };
            if let Some(why) = why {
                out.push(format!("{}: {what} is never offered ({why})", t.id));
            }
        }
    }
    out
}

#[test]
fn no_data_file_offers_what_is_never_offered() {
    let catalog = Catalog::shipped().unwrap_or_else(|p| {
        let lines: Vec<String> = p.iter().map(ToString::to_string).collect();
        panic!("{}", lines.join("\n"))
    });
    let refused = refused(&catalog);
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

/// A made-up file with one step in it.
fn with(step: &str) -> Vec<String> {
    let text = format!(
        r#"
area = "network"

[[tweak]]
id = "made-up"
name = "Made up"
does = "Made up."
loses = "Made up."
page = "services"
group = "Services"
words = []
level = "careful"
after = "restart"
admin = true
windows = [{{ from = 10240, proof = "tried: nothing, it is made up" }}]
source = [{{ url = "https://example.com/", licence = "facts" }}]

{step}
"#
    );
    let catalog = read(&[("network", &text)]).unwrap_or_else(|p| {
        let lines: Vec<String> = p.iter().map(ToString::to_string).collect();
        panic!("{}", lines.join("\n"))
    });
    refused(&catalog)
}

/// One of each reason, in whatever file and however it is spelled.
#[test]
fn a_file_that_offers_one_is_refused() {
    let service = |n: &str| {
        format!("[[tweak.service]]\nname = \"{n}\"\non = \"manual\"\noff = \"automatic\"")
    };
    let task =
        |p: &str| format!("[[tweak.task]]\npath = '{p}'\non = \"disabled\"\noff = \"enabled\"");
    let value = |k: &str, n: &str| {
        format!(
            "[[tweak.registry]]\nkey = 'HKLM\\SYSTEM\\CurrentControlSet\\Services\\{k}'\n\
             name = \"{n}\"\nkind = \"dword\"\non = 4\noff = 2"
        )
    };
    for (step, why) in [
        (service("PolicyAgent"), "security"),
        (service("w32time"), "updates"),
        (service("DNSCACHE"), "network"),
        (service("WbioSrvc"), "sign-in"),
        (service("RpcSs"), "core"),
        (service("VSS"), "backup"),
        (service("WpcMonSvc"), "family"),
        (value("Dhcp", "Start"), "network"),
        (value("wlidsvc", "start"), "sign-in"),
        (task(r"\Microsoft\Windows\SystemRestore\SR"), "backup"),
        (task(r"\microsoft\windows\chkdsk\ProactiveScan"), "drives"),
        (
            task(r"\Microsoft\Windows\Shell\FamilySafetyMonitor"),
            "family",
        ),
    ] {
        let refused = with(&step);
        assert_eq!(refused.len(), 1, "{step}\n{refused:?}");
        assert!(refused[0].ends_with(&format!("({why})")), "{refused:?}");
    }
    // What isn't on it, and a setting of a service that doesn't decide whether it runs.
    for step in [
        service("BoatSvc"),
        task(r"\Microsoft\Windows\Shell\Boats"),
        value(r"Dnscache\Parameters", "MaxCacheTtl"),
        value("Dhcp", "Boats"),
    ] {
        assert_eq!(with(&step), Vec::<String>::new(), "{step}");
    }
}

/// Each name once, so that a line taken out is really out.
#[test]
fn the_list_names_each_thing_once() {
    let mut names: Vec<String> = never()
        .into_iter()
        .map(|(k, _, n)| format!("{k} {n}"))
        .collect();
    assert!(names.len() > 100, "{}", names.len());
    names.sort();
    let all = names.len();
    names.dedup();
    assert_eq!(names.len(), all);
}
