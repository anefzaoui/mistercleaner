//! What Debloat's tab of ordinary programs and its AI features page ask Windows besides the
//! registry (#30, #31): which programs run, whether Recall is there, whether there is a neural
//! processor, and the account's Store packages. Only reads, through calls the app already makes.

use mcl_debloat::ai::Optional;
use mcl_debloat::apps::NoList;
use mcl_sysinfo::os::{Wmi, WmiRow};

/// The file names of the programs that run now, nothing else of them; none: Windows didn't say.
pub fn running() -> Option<Vec<String>> {
    let rows = super::wmi::query(r"ROOT\CIMV2", "SELECT Name FROM Win32_Process");
    let rows = rows.inspect_err(|e| {
        tracing::warn!("Debloat: Windows gave no list of what runs: {}", e.why());
    });
    Some(names(&rows.ok()?))
}

fn names(rows: &[WmiRow]) -> Vec<String> {
    let name = |row: &WmiRow| match row.get("Name") {
        Some(Wmi::Text(t)) => Some(t.clone()),
        _ => None,
    };
    rows.iter().filter_map(name).collect()
}

/// Windows' optional feature `Recall`.
pub fn recall() -> Optional {
    let query = "SELECT Name, InstallState FROM Win32_OptionalFeature WHERE Name = 'Recall'";
    match super::wmi::query(r"ROOT\CIMV2", query) {
        Ok(rows) => feature(&rows),
        Err(e) => {
            tracing::warn!(
                "Debloat: Windows didn't say whether it has Recall: {}",
                e.why()
            );
            Optional::Unread
        }
    }
}

fn feature(rows: &[WmiRow]) -> Optional {
    let Some(row) = rows.first() else {
        return Optional::Missing;
    };
    match row.get("InstallState") {
        Some(Wmi::Int(1)) => Optional::On,
        Some(Wmi::Int(2)) => Optional::Off,
        Some(Wmi::Int(3)) => Optional::Removed,
        _ => Optional::Unread,
    }
}

/// Whether Windows lists a neural processor: a device of its class for processors that only
/// compute (`ComputeAccelerator`); none when the list couldn't be read whole.
pub fn neural_processor() -> Option<bool> {
    const COMPUTE_ACCELERATOR: u128 = 0xf01a9d53_3ff6_48d2_9f97_c8a7004be10c;
    let (found, whole) = super::icon::present_devices_whole(COMPUTE_ACCELERATOR);
    if !whole {
        tracing::warn!("Debloat: Windows didn't list all neural processors");
    }
    any(found.len(), whole)
}

/// Whether there is any: a list that isn't whole can say yes, never no.
fn any(found: usize, whole: bool) -> Option<bool> {
    (found > 0 || whole).then_some(found > 0)
}

/// The names and versions of the account's Store packages: an empty list on a Windows without a
/// Store, none when they couldn't be read.
pub fn packages() -> Option<Vec<(String, [u16; 4])>> {
    match super::apps::packages() {
        // One that couldn't be read may be any of them.
        Ok(found) if found.unread > 0 => {
            tracing::warn!("Debloat: {} Store packages couldn't be read", found.unread);
            None
        }
        Ok(found) => Some(
            found
                .packages
                .into_iter()
                .map(|p| (p.name, p.version))
                .collect(),
        ),
        Err(NoList::NoStore) => Some(Vec::new()),
        Err(NoList::Failed(why)) => {
            tracing::warn!("Debloat: Windows gave no list of Store packages: {why}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(of: &[(&str, Wmi)]) -> WmiRow {
        of.iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect()
    }

    #[test]
    fn recalls_state_is_windows_own_number() {
        let of = |state: Wmi| feature(&[row(&[("InstallState", state)])]);
        assert_eq!(of(Wmi::Int(1)), Optional::On);
        assert_eq!(of(Wmi::Int(2)), Optional::Off);
        assert_eq!(of(Wmi::Int(3)), Optional::Removed);
        // 4 is Windows' own "unknown".
        assert_eq!(of(Wmi::Int(4)), Optional::Unread);
        assert_eq!(of(Wmi::Null), Optional::Unread);
        assert_eq!(feature(&[]), Optional::Missing);
    }

    #[test]
    fn a_failed_device_list_is_not_known() {
        assert_eq!(any(0, false), None);
        assert_eq!(any(0, true), Some(false));
        assert_eq!(any(1, false), Some(true));
    }

    #[test]
    fn a_process_without_a_name_is_passed_over() {
        let rows = [
            row(&[("Name", Wmi::Text("msedge.exe".into()))]),
            row(&[("Name", Wmi::Null)]),
        ];
        assert_eq!(names(&rows), ["msedge.exe"]);
    }

    /// In a test machine only: what the two pages read of it is printed.
    #[test]
    #[ignore = "reads the machine's real programs: run in a test machine"]
    fn vm_what_this_machine_says() {
        let running = running().expect("what runs");
        assert!(!running.is_empty());
        println!("RECALL\t{:?}", recall());
        println!("NEURAL\t{:?}", neural_processor());
        println!("PACKAGES\t{:?}", packages().map(|p| p.len()));
    }
}
