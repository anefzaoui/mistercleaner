use super::*;
use std::cell::Cell;

/// A row as WMI gives it: the properties asked for among its own (`__CLASS`, `__PATH`...).
fn row(name: &str, caption: Wmi, state: Wmi) -> WmiRow {
    let text = |t: &str| Wmi::Text(t.to_owned());
    [
        ("__CLASS", text("Win32_OptionalFeature")),
        ("__GENUS", Wmi::Int(2)),
        ("__DERIVATION", Wmi::List(vec![text("CIM_LogicalElement")])),
        ("__PATH", Wmi::Null),
        ("Name", text(name)),
        ("Caption", caption),
        ("InstallState", state),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

#[test]
fn wmis_rows_become_features_and_a_missing_state_stays_missing() {
    let text = |t: &str| Wmi::Text(t.to_owned());
    let rows = [
        row("TelnetClient", text("Telnet-Client"), Wmi::Int(2)),
        row(
            "NetFx3",
            text(".NET Framework 3.5 (enthält 2.0)"),
            Wmi::Int(3),
        ),
        row("Printing-Foundation-Features", Wmi::Null, Wmi::Int(1)),
        row("TFTP", text("TFTP-Client"), Wmi::Null),
        row("SMB1Protocol", text("SMB 1.0"), text("2")),
    ];
    let got = features_of(&rows).unwrap();
    let got: Vec<_> = got
        .iter()
        .map(|f| (f.name.as_str(), f.caption.as_deref(), f.state))
        .collect();
    assert_eq!(
        got,
        [
            ("TelnetClient", Some("Telnet-Client"), Some(2)),
            ("NetFx3", Some(".NET Framework 3.5 (enthält 2.0)"), Some(3)),
            ("Printing-Foundation-Features", None, Some(1)),
            // Neither of these says off.
            ("TFTP", Some("TFTP-Client"), None),
            ("SMB1Protocol", Some("SMB 1.0"), None),
        ]
    );
}

#[test]
fn a_feature_without_a_name_refuses_the_whole_answer() {
    let good = row("TFTP", Wmi::Null, Wmi::Int(1));
    let mut nameless = good.clone();
    nameless.remove("Name");
    assert_eq!(features_of(&[good.clone(), nameless]), Err(Why::Failed));
    let blank = row(" ", Wmi::Null, Wmi::Int(1));
    assert_eq!(features_of(&[good, blank]), Err(Why::Failed));
}

#[test]
fn each_way_wmi_fails_has_its_reason() {
    assert_eq!(why(WmiError::Missing), Why::Missing);
    assert_eq!(why(WmiError::Denied), Why::Denied);
    assert_eq!(why(WmiError::TimedOut), Why::TimedOut);
    assert_eq!(why(WmiError::Failed(-1)), Why::Failed);
}

#[test]
fn a_list_with_an_error_in_it_is_refused_whole() {
    let of = |end: u32| {
        names(move |i| {
            if i < 3 {
                Ok(format!("package {i}"))
            } else {
                Err(end)
            }
        })
    };
    assert_eq!(of(ERROR_NO_MORE_ITEMS).unwrap().len(), 3);
    let denied = Unlisted::Windows(ERROR_ACCESS_DENIED);
    assert_eq!(of(ERROR_ACCESS_DENIED), Err(denied));
    let most = MOST_KEYS as u32;
    let up_to = |n: u32| {
        names(move |i| {
            if i < n {
                Ok(String::new())
            } else {
                Err(ERROR_NO_MORE_ITEMS)
            }
        })
    };
    assert_eq!(up_to(most).unwrap().len(), MOST_KEYS);
    assert_eq!(up_to(most + 1), Err(Unlisted::TooMany));
}

#[test]
fn a_list_that_changes_while_it_is_read_is_read_again_then_refused() {
    let list = |n: usize| Ok(vec![String::new(); n]);
    let looks = Cell::new(0);
    // Changed during the first reading, not during the second.
    let once = || {
        looks.set(looks.get() + 1);
        Ok((4, if looks.get() == 1 { 1 } else { 2 }))
    };
    assert_eq!(steady(once, || list(4)).unwrap().len(), 4);
    assert_eq!(looks.get(), 4);
    let always = || {
        looks.set(looks.get() + 1);
        Ok((4, looks.get()))
    };
    assert_eq!(steady(always, || list(4)), Err(Unlisted::Moving));
    // Fewer names than Windows says there are.
    assert_eq!(steady(|| Ok((4, 1)), || list(3)), Err(Unlisted::Moving));
    let refused = || Err(ERROR_ACCESS_DENIED);
    let denied = Err(Unlisted::Windows(ERROR_ACCESS_DENIED));
    assert_eq!(steady(refused, || list(4)), denied);
}

/// A key of this test's own under HKEY_CURRENT_USER, kept in memory only (volatile) and removed
/// at the end.
struct OwnKey {
    path: String,
    h: RegKeyHandle,
}

impl OwnKey {
    fn new(what: &str) -> OwnKey {
        use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;
        let id = std::process::id();
        let path = format!(r"Software\MisterCleanerTest-components-{what}-{id}");
        let h = OwnKey::make(HKEY_CURRENT_USER, &path);
        OwnKey { path, h }
    }

    fn make(at: windows_sys::Win32::System::Registry::HKEY, path: &str) -> RegKeyHandle {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::System::Registry::{
            KEY_ALL_ACCESS, REG_OPTION_VOLATILE, RegCreateKeyExW,
        };
        let path = crate::win32::wide(path);
        let mut h = null_mut();
        // SAFETY: an open key or a root, a NUL-terminated path; `h` receives the key, which
        // RegKeyHandle closes.
        let r = unsafe {
            RegCreateKeyExW(
                at,
                path.as_ptr(),
                0,
                null(),
                REG_OPTION_VOLATILE,
                KEY_ALL_ACCESS,
                null(),
                &mut h,
                null_mut(),
            )
        };
        assert_eq!(r, ERROR_SUCCESS);
        RegKeyHandle(h)
    }

    /// Makes the subkey `name` with a value of type `kind`.
    fn package(&self, name: &str, value: &str, kind: u32, data: &[u8]) {
        use windows_sys::Win32::System::Registry::RegSetValueExW;
        let own = OwnKey::make(self.h.0, name);
        let value = crate::win32::wide(value);
        // SAFETY: an open key, a NUL-terminated name, and `data` of the length given.
        let r = unsafe {
            RegSetValueExW(
                own.0,
                value.as_ptr(),
                0,
                kind,
                data.as_ptr(),
                data.len() as u32,
            )
        };
        assert_eq!(r, ERROR_SUCCESS);
    }
}

impl Drop for OwnKey {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
        let path = crate::win32::wide(&self.path);
        // SAFETY: a NUL-terminated path of this test's own key.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, path.as_ptr()) };
    }
}

/// The key as Windows has it: thousands of updates' packages, and the ones the page wants after
/// the first 1,024, some with a state that can't be used.
#[test]
fn packages_far_down_a_long_list_are_found_with_their_states() {
    use windows_sys::Win32::System::Registry::{REG_DWORD, REG_SZ};
    let own = OwnKey::new("packages");
    assert_eq!(packages(View::User, &own.path), Err(Why::Empty));
    for i in 0..1500 {
        // Before every name the page wants, as Windows sorts them.
        let name = format!("A_Package_{i}_for_KB5000001~31bf3856ad364e35~amd64~~10.0.1.1");
        OwnKey::make(own.h.0, &name);
    }
    let ssh = "OpenSSH-Client-Package~31bf3856ad364e35~amd64~~10.0.1.1";
    let pad = "Microsoft-Windows-WordPad-FoD-Package~31bf3856ad364e35~amd64~de-DE~10.0.1.1";
    let xps = "Microsoft-Windows-Xps-Xps-Viewer-Opt-Package~31bf3856ad364e35~amd64~~10.0.1.1";
    own.package(ssh, "CurrentState", REG_DWORD, &0x70u32.to_le_bytes());
    own.package(pad, "CurrentState", REG_SZ, &[b'7', 0, 0, 0]);
    own.package(xps, "Visibility", REG_DWORD, &1u32.to_le_bytes());
    let mut got = packages(View::User, &own.path).unwrap();
    got.sort_by(|a, b| a.name.cmp(&b.name));
    let want = [(pad, None), (xps, None), (ssh, Some(0x70))];
    let want = want.map(|(name, state)| Package {
        name: name.to_owned(),
        state,
    });
    assert_eq!(got, want);
}

#[test]
fn a_key_that_isnt_there_is_missing_not_empty() {
    let gone = format!(
        r"Software\MisterCleanerTest-components-none-{}",
        std::process::id()
    );
    assert_eq!(packages(View::User, &gone), Err(Why::Missing));
}

/// In a test machine only (its own components are printed): what the page is given and what it
/// makes of it, in the lines `probe.ps1` writes, to compare with Windows' own tools.
#[test]
#[ignore = "reads the machine's real components: run in a test machine"]
fn vm_the_real_lists() {
    let started = Instant::now();
    let found = found();
    println!("READ\t{} ms", started.elapsed().as_millis());
    println!("BUILD\t{}", found.build);
    println!("EDITION\t{:?}\t{}", found.edition, found.restart);
    match &found.features {
        Ok(all) => {
            for f in all {
                println!("F\t{}\t{:?}\t{:?}", f.name, f.state, f.caption);
            }
        }
        Err(why) => println!("NOFEATURES\t{why:?}"),
    }
    match &found.packages {
        Ok(all) => {
            for p in all {
                println!("P\t{}\t{:?}", p.name, p.state);
            }
        }
        Err(why) => println!("NOPACKAGES\t{why:?}"),
    }
    let shown = mcl_debloat::components::Components::new(found);
    for i in &shown.items {
        println!("ROW\t{:?}\t{}\t{:?}\t{:?}", i.kind, i.id, i.state, i.group);
    }
    println!("END");
    assert_eq!(shown.no_features, None);
}
