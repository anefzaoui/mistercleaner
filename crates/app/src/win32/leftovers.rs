//! What the Registry section's scan asks this PC ([`mcl_registry::Pc`], #20): keys and values as
//! the change engine reads them, raw and never through a link key, and files as the Tools pages
//! judge them. Reading only, and nothing outside this PC is asked.

use mcl_changes::{NamedValue, RegKey, RegRoot, RegTree};
use mcl_registry::{Listed, Pc, There, Unread};
use windows_sys::Win32::System::Registry::KEY_READ;

use super::changes::{Listing, export_tree, keys_up_to, open_key, two_registry_views};
use super::changes::{system_function, values_up_to, view_flag};
use super::programs::ThisPc;
use crate::registry::place;
use crate::tools;

/// The most values or keys read of one key.
const MOST: usize = 100_000;

/// This PC, for the Registry section's scan.
pub struct ThisRegistry;

/// Whether an account with this answer of `GetProfileType` takes its settings to other PCs, or
/// gets them from elsewhere. Only a plain local profile (0) surely doesn't; no answer says nothing.
fn may_roam(profile: Option<u32>) -> bool {
    profile != Some(0)
}

/// What Windows says of the account's profile: `PT_ROAMING`, `PT_TEMPORARY`, `PT_MANDATORY`. Every
/// Windows since 2000 has the function, in a library nothing else here needs.
fn profile_type() -> Option<u32> {
    type GetProfileType = unsafe extern "system" fn(*mut u32) -> i32;
    let f = system_function("userenv.dll", c"GetProfileType")?;
    let mut flags = 0;
    // SAFETY: GetProfileType has this signature (userenv.h); `flags` receives a DWORD.
    let done = unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, GetProfileType>(f)(&mut flags)
    };
    (done != 0).then_some(flags)
}

fn listed<T>(l: Listing<T>) -> Listed<T> {
    Listed {
        items: l.items,
        odd: l.odd,
        cut: l.cut,
    }
}

impl Pc for ThisRegistry {
    fn two_views(&self) -> bool {
        // Not known: both are asked, and 32-bit Windows gives the same key for both.
        two_registry_views().unwrap_or(true)
    }

    fn windows(&self) -> Option<String> {
        let folder = super::machine_folders().windows?;
        folder.into_os_string().into_string().ok()
    }

    fn expand(&self, text: &str) -> String {
        tools::variables(text, &ThisPc).unwrap_or_else(|| text.to_owned())
    }

    fn account_classes(&self) -> Result<RegKey, Unread> {
        let sid = super::user_sid().ok_or(Unread)?;
        Ok(RegKey::new(RegRoot::Users, &format!("{sid}_Classes")))
    }

    fn roams(&self) -> bool {
        may_roam(profile_type())
    }

    fn values(&self, key: &RegKey) -> Result<Listed<NamedValue>, Unread> {
        match open_key(key, KEY_READ) {
            Ok(Some(h)) => values_up_to(&h, MOST).map(listed).map_err(|_| Unread),
            Ok(None) => Ok(Listed::default()),
            Err(_) => Err(Unread),
        }
    }

    fn keys(&self, key: &RegKey) -> Result<Listed<String>, Unread> {
        match open_key(key, KEY_READ) {
            Ok(Some(h)) => keys_up_to(&h, MOST).map(listed).map_err(|_| Unread),
            Ok(None) => Ok(Listed::default()),
            Err(_) => Err(Unread),
        }
    }

    fn key_exists(&self, key: &RegKey) -> Result<bool, Unread> {
        let key = open_key(key, KEY_READ).map_err(|_| Unread)?;
        Ok(key.is_some())
    }

    fn tree(&self, key: &RegKey) -> Result<Option<RegTree>, Unread> {
        let Some(h) = open_key(key, KEY_READ).map_err(|_| Unread)? else {
            return Ok(None);
        };
        let name = key.path.rsplit('\\').next().unwrap_or_default().to_owned();
        let tree = export_tree(&h, name, view_flag(key.view)).map_err(|_| Unread)?;
        Ok(Some(tree))
    }

    fn at(&self, path: &str) -> There {
        place::at(path, &ThisPc)
    }

    fn program(&self, line: &str) -> There {
        place::program(line, &ThisPc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win32::tests::{mount_on, scratch, unmount};
    use mcl_registry::{Check, real_key, scan};

    /// `HKCU\Software\Classes` is Windows' own link, which isn't followed: the key it leads to opens
    /// by its real name. Only whether it opens is asked.
    #[test]
    fn the_accounts_classes_open_by_their_real_name() {
        let classes = RegKey::new(RegRoot::CurrentUser, r"Software\Classes");
        assert_eq!(ThisRegistry.key_exists(&classes), Err(Unread), "the link");
        let real = real_key(&ThisRegistry, &classes).unwrap();
        assert_eq!(ThisRegistry.key_exists(&real), Ok(true));
    }

    #[test]
    fn only_a_plain_local_profile_stays_on_its_pc() {
        assert!(!may_roam(Some(0)));
        // Temporary, roaming, mandatory, roaming and here before; no answer.
        for profile in [Some(1), Some(2), Some(4), Some(8), Some(10), None] {
            assert!(may_roam(profile), "{profile:?}");
        }
        assert!(profile_type().is_some(), "Windows answers");
    }

    /// A folder another disk is mounted on, that disk not plugged in: Windows says that nothing is
    /// there, which proves nothing. The volume named here never existed.
    #[test]
    fn on_a_mounted_disk_that_isnt_there_nothing_is_known() {
        let dir = scratch();
        let games = dir.path().join("Games");
        std::fs::create_dir(&games).unwrap();
        let tool = games.join(r"Tool\tool.exe").to_str().unwrap().to_owned();
        let line = format!("\"{tool}\" /x");
        // Before the disk is mounted, surely nothing.
        assert_eq!(ThisRegistry.at(&tool), There::Missing);
        assert_eq!(ThisRegistry.program(&line), There::Missing);
        let volume = r"Volume{1b2c3d4e-0000-0000-0000-100000000000}\";
        mount_on(&games, std::path::Path::new(volume));
        let said = (
            ThisRegistry.at(&tool),
            ThisRegistry.program(&line),
            ThisRegistry.at(games.to_str().unwrap()),
        );
        // Off again first: the clean-up is to find a plain folder.
        unmount(&games);
        assert_eq!(said, (There::Unknown, There::Unknown, There::Unknown));
    }

    /// A value without data, as many programs write them (`OpenWithProgids`), doesn't keep its key
    /// from being read. In a key of the test's own.
    #[test]
    fn a_value_without_data_is_read() {
        use mcl_changes::{RegRoot, RegValue, System};
        let name = format!(r"Software\MisterCleanerTest-empty-{}", std::process::id());
        let key = RegKey::new(RegRoot::CurrentUser, &name);
        let mut sys = crate::win32::changes::Win32System::new();
        let empty = [0, 1, 3, 4].map(|kind| NamedValue {
            name: format!("type {kind}"),
            value: RegValue {
                kind,
                data: Vec::new(),
            },
        });
        for v in &empty {
            sys.reg_set_value(&key, &v.name, &v.value).unwrap();
        }
        let (values, tree) = (ThisRegistry.values(&key), ThisRegistry.tree(&key));
        sys.reg_delete_key(&key).unwrap();
        assert_eq!(values.unwrap().items, empty);
        assert_eq!(tree.unwrap().unwrap().values, empty);
    }

    /// The backup file of a key with every odd thing in it, read in by Windows' own `reg.exe`, gives
    /// the same key. In a key of the test's own.
    #[test]
    fn windows_reads_the_backup_file_back_the_same() {
        use mcl_changes::{RegRoot, RegValue};
        use std::os::windows::process::CommandExt;
        let reg = |args: &[&str]| {
            let mut cmd = std::process::Command::new("reg.exe");
            // Without a console window.
            cmd.args(args).creation_flags(0x0800_0000).output().unwrap()
        };
        let raw = |kind, data: &[u8]| RegValue {
            kind,
            data: data.to_vec(),
        };
        let long: Vec<u8> = (0..=255).cycle().take(5000).collect();
        let values = [
            ("", RegValue::sz("the default")),
            ("@", RegValue::sz("not the default")),
            (
                r#"C:\Users\someone\a "b".exe"#,
                RegValue::sz(r#""C:\a b\c.exe" /x"#),
            ),
            ("empty", RegValue::sz("")),
            ("; [x]=\"y\"", RegValue::sz("; [x]")),
            ("Größe 船", RegValue::sz("Größe 船")),
            ("no end", raw(1, &[65, 0])),
            ("half", raw(1, &[65, 0, 66])),
            ("in the middle", raw(1, &[65, 0, 0, 0, 66, 0, 0, 0])),
            ("lines", RegValue::sz("a\r\nb")),
            ("no text", raw(1, &[])),
            ("variable", raw(2, &[37, 0, 65, 0, 37, 0, 0, 0])),
            ("bytes", raw(3, &long)),
            ("no bytes", raw(3, &[])),
            ("number", RegValue::dword(0xFFFF_FFFE)),
            ("short number", raw(4, &[1])),
            ("list", raw(7, &[65, 0, 0, 0, 66, 0, 0, 0, 0, 0])),
            ("big", RegValue::qword(u64::MAX)),
            ("none", raw(0, &[1, 2])),
            ("no type", raw(0x1234, &[9])),
        ]
        .map(|(name, value)| NamedValue {
            name: name.into(),
            value,
        });
        let sub = |name: &str, values: &[NamedValue]| RegTree {
            name: name.into(),
            values: values.to_vec(),
            ..RegTree::default()
        };
        let name = format!("MisterCleanerTest-reg-{}", std::process::id());
        let mut tree = sub(&name, &values);
        tree.subkeys = vec![sub("Empty", &[]), sub("a]b [c]", &values[..3])];
        let key = RegKey::new(RegRoot::CurrentUser, &format!(r"Software\{name}"));
        let entry = mcl_registry::Entry::Key {
            key: key.clone(),
            tree: tree.clone(),
        };
        let dir = scratch();
        let path = dir.path().join("backup.reg");
        let bytes = mcl_registry::backup::file(&[&entry], &["A test"]).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let import = reg(&["import", path.to_str().unwrap()]);
        let read = ThisRegistry.tree(&key);
        reg(&["delete", &format!(r"HKCU\Software\{name}"), "/f"]);
        assert!(import.status.success(), "{import:?}");
        // In the order of their names, and without what the format has no place for.
        fn plain(mut t: RegTree) -> RegTree {
            t.values.sort_by(|a, b| a.name.cmp(&b.name));
            t.subkeys.sort_by(|a, b| a.name.cmp(&b.name));
            RegTree {
                name: t.name,
                values: t.values,
                subkeys: t.subkeys.into_iter().map(plain).collect(),
                ..RegTree::default()
            }
        }
        let (read, tree) = (plain(read.unwrap().unwrap()), plain(tree));
        // Windows ends a text that had no end; nothing else is another.
        fn same(r: &RegTree, w: &RegTree) {
            assert_eq!(r.name, w.name);
            assert_eq!(r.values.len(), w.values.len(), "{}", r.name);
            for (r, w) in r.values.iter().zip(&w.values) {
                let mut ended = w.clone();
                ended.value.data.extend([0, 0]);
                let had_no_end = ["no end", "half"].contains(&w.name.as_str());
                assert!(r == w || had_no_end && *r == ended, "{r:?} for {w:?}");
            }
            assert_eq!(r.subkeys.len(), w.subkeys.len(), "{}", r.name);
            r.subkeys
                .iter()
                .zip(&w.subkeys)
                .for_each(|(r, w)| same(r, w));
        }
        same(&read, &tree);
    }

    /// The scan of the machine it runs on, a line per check and per issue: compared with what was
    /// put there (tools outside this repository plant it). Without the switch it reads nothing.
    #[test]
    #[ignore = "scans the machine's real registry: run in a test machine"]
    fn vm_the_real_scan() {
        let real = std::env::var("MCL_REGISTRY_REAL").is_ok_and(|v| v == "1");
        assert!(real, "only in a test machine, with MCL_REGISTRY_REAL=1");
        let start = std::time::Instant::now();
        let mut entries = Vec::new();
        let report = scan(&ThisRegistry, &Check::ALL, &mut |p| {
            if p.done == p.of {
                entries.push((p.check, p.of));
            }
            true
        });
        for (check, of) in &entries {
            println!("CHECK\t{check:?}\t{of}");
        }
        for f in &report.findings {
            let doubt = f.doubt.map_or("ticked".into(), |d| format!("{d:?}"));
            let key = f.entry.key();
            println!("ISSUE\t{:?}\t{doubt}\t{key}\t{:?}", f.check, f.data);
        }
        for key in &report.unread {
            println!("UNREAD\t{key}");
        }
        println!("REST\t{}\t{}", report.odd, report.cut.len());
        println!("TOOK\t{} ms", start.elapsed().as_millis());
        assert_eq!(entries.len(), Check::ALL.len());
    }
}
