//! The Windows Update reader's own rules. No test here asks Windows Update: [`session`] refuses,
//! which the first one holds.

use std::cell::Cell;

use windows::Win32::Foundation::{DECIMAL_0, DECIMAL_0_0, DECIMAL_1};

use super::*;

#[test]
fn a_test_never_asks_windows_update() {
    if std::env::var_os("MCL_VM_UPDATES").is_some() {
        return;
    }
    let refused = Fail::Code(E_ABORT.0);
    assert_eq!(search(What::Offered, &|| false), Err(refused));
    assert_eq!(search(What::Installed, &|| false), Err(refused));
    assert_eq!(history(&|| false), Err(refused));
}

/// Windows Update leaves out an update another one replaces unless it is asked for them too: a hidden
/// one left out would read as "No update is hidden."
#[test]
fn replaced_updates_are_asked_for_where_the_list_is_to_be_whole() {
    let [offered, hidden] = questions(What::Offered) else {
        panic!("two questions")
    };
    assert!(offered.online && !offered.replaced);
    assert!(!hidden.online && hidden.replaced);
    assert!(hidden.criteria.contains("IsHidden=1"));
    let [installed] = questions(What::Installed) else {
        panic!("one question")
    };
    assert!(!installed.online && installed.replaced);
}

#[test]
fn a_size_is_a_whole_number_or_not_known() {
    let of = |low: u64, scale: u8, sign: u8, high: u32| {
        whole(DECIMAL {
            wReserved: 0,
            Anonymous1: DECIMAL_0 {
                Anonymous: DECIMAL_0_0 { scale, sign },
            },
            Hi32: high,
            Anonymous2: DECIMAL_1 { Lo64: low },
        })
    };
    assert_eq!(of(812_345_678, 0, 0, 0), Some(812_345_678));
    assert_eq!(of(12_345, 2, 0, 0), Some(123));
    assert_eq!(of(5, 0, 0x80, 0), None, "negative");
    assert_eq!(of(5, 0, 0, 1), None, "past 64 bits");
    assert_eq!(of(5, 28, 0, 0), None);
}

#[test]
fn a_drivers_day_is_the_day_written_on_it() {
    for (date, want) in [
        (25_569.0, "1970-01-01"),
        (45_351.0, "2024-02-29"),
        (46_095.0, "2026-03-14"),
        (46_095.75, "2026-03-14"),
        (36_526.0, "2000-01-01"),
    ] {
        assert_eq!(written_day(date).as_deref(), Some(want), "{date}");
    }
    assert_eq!(written_day(f64::NAN), None);
    assert_eq!(written_day(0.0), None);
}

#[test]
fn a_devices_driver_date_is_read_as_the_same_day() {
    use windows_sys::Win32::Devices::Properties::{DEVPROP_TYPE_FILETIME, DEVPROP_TYPE_STRING};
    // 2026-03-14, 00:00: 134,179,200,000,000,000 ticks of 100 ns since 1601.
    let ticks = 134_179_200_000_000_000_u64.to_le_bytes();
    let day = filetime_day(DEVPROP_TYPE_FILETIME, &ticks);
    assert_eq!(day.as_deref(), Some("2026-03-14"));
    assert_eq!(filetime_day(DEVPROP_TYPE_STRING, &ticks), None);
    assert_eq!(filetime_day(DEVPROP_TYPE_FILETIME, &ticks[..4]), None);
}

#[test]
fn a_driver_is_matched_by_the_devices_ids_in_any_case() {
    let present = |ids: &[&str], name: &str| Present {
        ids: ids.iter().map(|s| (*s).to_owned()).collect(),
        device: Device {
            name: name.into(),
            ..Device::default()
        },
    };
    let all = [
        present(
            &[r"PCI\VEN_0000&DEV_0001&REV_01", r"PCI\VEN_0000&DEV_0001"],
            "a",
        ),
        present(&[r"USB\VID_0000"], "b"),
    ];
    let names = |id| -> Vec<String> {
        let of = devices_of(id, &all);
        of.into_iter().map(|d| d.name).collect()
    };
    assert_eq!(names(Some(r"pci\ven_0000&dev_0001")), ["a"]);
    // Only the whole id: the start of one is another device.
    assert!(names(Some(r"USB\VID")).is_empty());
    assert!(names(None).is_empty());
}

#[test]
fn a_stop_is_passed_on_once_and_the_wait_ends_with_the_job() {
    let (looks, aborts) = (Cell::new(0), Cell::new(0));
    let done = || {
        looks.set(looks.get() + 1);
        Ok(looks.get() == 3)
    };
    let abort = || {
        aborts.set(aborts.get() + 1);
        Ok(())
    };
    assert!(wait(done, abort, &|| true).unwrap() == Waited::Stopped);
    assert_eq!((looks.get(), aborts.get()), (3, 1));
    // A job that is done isn't stopped any more.
    assert!(wait(|| Ok(true), || panic!("no abort"), &|| true).unwrap() == Waited::Done);
}

/// A job Windows didn't let go of still runs Windows Update's code: COM stays started then, or that
/// code could be unloaded under it.
#[test]
fn com_stays_while_a_job_is_left_behind() {
    COM_STAYS.set(false);
    let never = || Ok(false);
    let waited = wait_for(never, || Ok(()), &|| true, Duration::ZERO).unwrap();
    assert!(waited == Waited::Left);
    assert!(COM_STAYS.get());
    COM_STAYS.set(false);
    assert!(wait(|| Ok(true), || Ok(()), &|| false).unwrap() == Waited::Done);
    assert!(!COM_STAYS.get());
}

/// In a test machine only: what this Windows says of its installed updates and its history, one
/// line each, to compare with Settings. Nothing goes online. `MCL_VM_UPDATES=1`.
#[test]
#[ignore = "asks the machine's Windows Update: run in a test machine"]
fn vm_the_installed_updates_and_the_history() {
    println!("STANDING\t{:?}", standing());
    let installed = search(What::Installed, &|| false).unwrap();
    println!(
        "SERVICE\t{:?}\t{}",
        installed.service, installed.restart_waits
    );
    for u in &installed.updates {
        println!("INSTALLED\t{u:?}");
    }
    for e in history(&|| false).unwrap().entries {
        println!("HISTORY\t{e:?}\t{}", e.result());
    }
}

/// In a test machine with the internet only: what Windows offers it. `MCL_VM_UPDATES=1`.
#[test]
#[ignore = "asks Microsoft's update service: run in a test machine"]
fn vm_the_offered_updates() {
    let answer = search(What::Offered, &|| false).unwrap();
    println!("ANSWER\t{:?}\t{:?}", answer.service, answer.partly);
    for u in &answer.updates {
        println!("OFFERED\t{:?}\t{u:?}", u.group());
    }
}
