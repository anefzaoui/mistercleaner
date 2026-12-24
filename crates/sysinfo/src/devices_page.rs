//! The Graphics, Optical Drives, Audio and Peripherals pages (#77), from the one list of devices
//! (`devices.rs`) and, for the adapters' load, memory and temperature, the live values.

use crate::devices::{self, Device, Devices, Link, Printer, Screen, class};
use crate::edid;
use crate::live::{Gpu, Live};
use crate::model::{Column, Page, Row, Section, Table, icon};
use crate::pci;
use crate::summary::{Got, NOT_READ, gpu_rows};

const NOT_SAID: &str = "Windows doesn't say";

/// The page of one of the four categories; none for another id.
pub fn page(id: &str, got: Got<'_, Devices>, now: Option<&Live>) -> Option<Page> {
    let title = match id {
        "graphics" => "Graphics",
        "optical" => "Optical Drives",
        "audio" => "Audio",
        "peripherals" => "Peripherals",
        _ => return None,
    };
    let why = match got {
        Got::Read(d) if d.devices.is_some() => None,
        Got::Read(_) => Some("Windows didn't give its list of devices"),
        _ => Some(got.why()),
    };
    let mut sections = match (got, why) {
        (Got::Read(d), None) => match id {
            "graphics" => graphics(d, now),
            "optical" => optical(d),
            "audio" => audio(d),
            _ => peripherals(d),
        },
        (_, why) => {
            let why = why.unwrap_or(NOT_READ);
            let mut all = vec![Section::new("Devices").row(Row::missing("Devices", why))];
            // The load and the memory don't wait for the list.
            if id == "graphics" {
                all.extend(gpus(now).iter().map(adapter_alone));
            }
            all
        }
    };
    if got.get().is_some_and(|d| d.cut) {
        let why = format!(
            "not listed: Windows has more than the {} read here",
            devices::MOST
        );
        sections.push(Section::new("The rest").row(Row::missing("Other devices", why)));
    }
    Some(Page {
        id: id.into(),
        title: title.into(),
        note: None,
        sections,
    })
}

/// The live values of the adapters; none once their reader has failed.
fn gpus(now: Option<&Live>) -> &[Gpu] {
    now.filter(|l| !l.failed).map_or(&[], |l| &l.gpus)
}

/// A device's own icon: its class's when it has none, as the icon layer finds out.
fn icon_of(d: &Device) -> String {
    icon::device(&d.base.instance)
}

/// A section for a device, with its own icon, known by its instance id when others come and go.
fn section(title: &str, d: &Device) -> Section {
    Section {
        item_icon: Some(icon_of(d)),
        key: Some(d.base.instance.to_lowercase()),
        ..Section::new(title)
    }
}

/// Whether a device's name may be one a person gave it: a Bluetooth device and a phone on USB
/// bring their own ("Sam's phone"), and Windows names other things after them, such as the sound.
fn personal(all: &Devices, d: &Device) -> bool {
    let brought = |d: &Device| {
        let link = match d.class.as_str() {
            class::BLUETOOTH => Link::Bluetooth,
            // On USB: Windows lists each stick's volume as a portable device too, by software.
            class::PORTABLE => Link::Usb,
            _ => return false,
        };
        all.link(d) == Some(link) && !d.base.name.trim().is_empty()
    };
    if d.class == class::PORTABLE || all.link(d) == Some(Link::Bluetooth) {
        return true;
    }
    let name = d.base.name.to_lowercase();
    let mut all_of_it = all.devices.iter().flatten();
    all_of_it.any(|b| brought(b) && name.contains(b.base.name.trim().to_lowercase().as_str()))
}

/// A table of devices, with their icons; a name a person may have given is private.
fn device_table(
    all: &Devices,
    these: &[&Device],
    columns: Vec<Column>,
    rows: Vec<Vec<String>>,
) -> Table {
    let table = Table::new(columns, rows).icons(these.iter().map(|d| Some(icon_of(d))).collect());
    let own = these.iter().enumerate().filter(|(_, d)| personal(all, d));
    own.fold(table, |table, (n, _)| table.private_cell(n, 0))
}

/// A fact Windows may not have.
fn or(label: &str, value: Option<&str>) -> Row {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) => Row::new(label, v),
        None => Row::missing(label, NOT_SAID),
    }
}

fn name(d: &Device) -> &str {
    let name = d.base.name.trim();
    if name.is_empty() {
        "Unnamed device"
    } else {
        name
    }
}

/// "2024-05-14".
fn day(days: i64) -> String {
    let (y, m, d) = crate::os::civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// "31.0.15.3623, 2024-05-14, from Example".
fn driver(d: &Device) -> Option<String> {
    let version = d.base.driver_version.clone()?;
    let date = d.driver_day.map(day);
    let from = d.driver_from.as_ref().map(|from| format!("from {from}"));
    let parts: Vec<String> = [Some(version), date, from].into_iter().flatten().collect();
    Some(parts.join(", "))
}

fn driver_row(d: &Device) -> Row {
    match driver(d) {
        Some(text) => Row::new("Driver", text),
        None => Row::missing("Driver", "none, or Windows doesn't say"),
    }
    .hint("The program Windows talks to the device with: its version, its date and who gave it. Windows' own drivers all carry the date 2006-06-21, however new they are.")
}

/// Whether it works, in words.
fn state(d: &Device) -> Row {
    match d.base.problem {
        None => Row::missing("State", NOT_SAID),
        Some(0) => Row::new("State", "works"),
        Some(code) => Row::new(
            "State",
            format!("{} (code {code})", devices::problem_text(code)),
        ),
    }
    .hint("As Windows' Device Manager has it, with the number of the problem if there is one.")
}

/// The section of an adapter whose device Windows doesn't list, or not yet.
fn adapter_alone(g: &Gpu) -> Section {
    let mut out = Section::new(&g.name);
    out.item_icon = Some(icon::DISPLAY.into());
    out.key = Some(format!("gpu:{}", g.name));
    gpu_rows(g).into_iter().fold(out, Section::row)
}

fn graphics(all: &Devices, now: Option<&Live>) -> Vec<Section> {
    let mut out = Vec::new();
    // Two adapters of one name: the first live one goes to the first, and so on.
    let mut live: Vec<&Gpu> = gpus(now).iter().collect();
    for d in all.of(&[class::DISPLAY]) {
        let mut s = section(name(d), d);
        if let Some(at) = live.iter().position(|g| g.name == d.base.name) {
            s = gpu_rows(live.remove(at)).into_iter().fold(s, Section::row);
        }
        s = s
            .row(or("Maker", d.base.maker.as_deref()))
            .row(driver_row(d));
        if let Some(ids) = crate::board::ids_text(&pci::ids(&d.base)) {
            s = s.row(
                Row::new("PCI ids", ids)
                    .hint("The maker's number and the chip's, by which a driver is found for it."),
            );
            s = s.row(
                match pci::link_text(&d.base) {
                    Some(link) => Row::new("Link", format!("PCI Express {link}")),
                    None => Row::missing("Link", NOT_SAID),
                }
                .hint("The connection to the processor: its generation and lanes. It slows down by itself while there is little to do."),
            );
        }
        out.push(s.row(state(d)));
    }
    out.extend(live.into_iter().map(adapter_alone));
    if out.is_empty() {
        out.push(Section::new("Adapters").row(Row::missing("Adapter", "none found")));
    }
    let monitors = all.of(&[class::MONITOR]);
    if monitors.is_empty() {
        out.push(Section::new("Monitors").row(Row::missing("Monitor", "none is connected")));
    }
    out.extend(monitors.into_iter().map(|d| monitor(all, d)));
    out
}

fn monitor(all: &Devices, d: &Device) -> Section {
    let e = all.edid(d);
    let own = e.and_then(|e| e.name.as_deref());
    let mut s = section(own.unwrap_or(name(d)), d);
    let screen = all.screen(d);
    match screen.and_then(|on| Some((on, on.mode?))) {
        Some((on, mode)) => {
            let hertz = mode.hertz.map_or(String::new(), |h| format!(" at {h} Hz"));
            s = s.row(Row::new(
                "Shows",
                format!("{} x {}{hertz}", mode.width, mode.height),
            ));
            s = s.row(
                Row::new("Colours", format!("{} bits for each pixel", mode.bits))
                    .hint("As Windows' desktop has them: 32 bits are 8 for each of red, green and blue, and 8 that aren't shown."),
            );
            let main = if on.primary {
                "the main screen"
            } else {
                "beside the main screen"
            };
            let (x, y) = mode.at;
            s = s.row(
                Row::new("On the desktop", format!("{main}, at {x}, {y}")).hint(
                    "Where its top left corner is, counted from the main screen's, in pixels.",
                ),
            );
            s = s.row(Row::new("Connected to", &on.adapter));
        }
        None => {
            // Only a whole list says that this monitor isn't in it.
            let whole = |all: &Vec<Screen>| all.iter().all(|s| s.monitor.is_some());
            let unused = screen.is_none() && all.screens.as_ref().is_some_and(whole);
            let why = if unused {
                "nothing now: the desktop doesn't use it"
            } else {
                "not read: Windows didn't say what is on it"
            };
            s = s.row(Row::missing("Shows", why));
        }
    }
    let Some(e) = e else {
        return s
            .row(Row::missing(
                "The monitor's own facts",
                "Windows has no description from it (EDID) that can be read",
            ))
            .row(driver_row(d))
            .row(state(d));
    };
    s = s.row(
        match e.native {
            Some((w, h, rate)) => Row::new(
                "Own resolution",
                format!("{w} x {h} at {:.2} Hz", f64::from(rate) / 100.0),
            ),
            None => Row::missing("Own resolution", "the monitor doesn't say"),
        }
        .hint("The mode it is made for, where each pixel of the picture is one of the panel's."),
    );
    s = s.row(match e.size_mm {
        Some((w, h)) => Row::new(
            "Size",
            format!(
                "{:.1} inches ({:.1} x {:.1} cm)",
                edid::inches((w, h)),
                f64::from(w) / 10.0,
                f64::from(h) / 10.0
            ),
        ),
        None => Row::missing("Size", "the monitor doesn't say"),
    });
    s = s.row(
        match e.digital {
            None => Row::new("Input", "analog (VGA)"),
            Some(input) => {
                let by = input.connection.unwrap_or("digital");
                let bits = input.bits.map(|b| format!(", {b} bits for each colour"));
                Row::new("Input", format!("{by}{}", bits.unwrap_or_default()))
            }
        }
        .hint("What the monitor says of the input in use."),
    );
    s = s.row(or("Maker", e.maker.as_deref().map(edid::maker_name)));
    s = s.row(match (e.week, e.model_year) {
        (_, true) => Row::new("Model of", e.year.to_string()),
        (Some(w), _) => Row::new("Made in", format!("week {w} of {}", e.year)),
        (None, _) => Row::new("Made in", e.year.to_string()),
    });
    s = s.row(match &e.serial {
        Some(serial) => Row::new("Serial number", serial).private(),
        None => Row::missing("Serial number", "the monitor doesn't say"),
    });
    s.row(driver_row(d)).row(state(d))
}

fn optical(all: &Devices) -> Vec<Section> {
    let drives = all.of(&[class::CDROM]);
    if drives.is_empty() {
        let none = Row::new("Drives", "none").hint("A drive that is switched off in the firmware's setup, or a USB one that isn't plugged in, isn't here.");
        return vec![Section::new("Drives").row(none)];
    }
    let one = |d: &Device| {
        section(name(d), d)
            .row(link_row(all, d))
            .row(
                Row::missing("Discs", "not asked: it could start the drive")
                    .hint("Which kinds of disc it reads and writes, and the one inside: only the drive itself can say."),
            )
            .row(driver_row(d))
            .row(state(d))
    };
    drives.into_iter().map(one).collect()
}

fn link_row(all: &Devices, d: &Device) -> Row {
    or("Connected by", all.link(d).map(Link::text))
}

fn audio(all: &Devices) -> Vec<Section> {
    // An endpoint's id starts with 0.0.0 for one that plays, 0.0.1 for one that records.
    let ends = all.of(&[class::AUDIO_ENDPOINT]);
    let flows = |d: &Device, way: &str| {
        let id = d.base.instance.to_lowercase();
        id.contains(&format!("{{0.0.{way}."))
    };
    let list = |title: &str, way: &str, none: &str| {
        let these: Vec<&Device> = ends.iter().copied().filter(|d| flows(d, way)).collect();
        if these.is_empty() {
            return Section::new(title).row(Row::missing("Devices", none));
        }
        let rows = these.iter().map(|d| vec![name(d).to_string()]).collect();
        with_table(
            Section::new(title),
            device_table(all, &these, vec![Column::new("Device")], rows),
        )
    };
    let mut out = if ends.is_empty() {
        // Windows 7 has them, but not in its list of devices.
        let why = "not in the list this Windows gives";
        vec![Section::new("Playing and recording").row(Row::missing("Devices", why))]
    } else {
        vec![
            list("Playing", "0", "none is connected"),
            list("Recording", "1", "none is connected"),
        ]
    };
    for d in all.of(&[class::MEDIA]) {
        // A heading can't be hidden in a copy: the name goes into a row that can.
        let own = personal(all, d);
        let title = if own { "Bluetooth sound" } else { name(d) };
        let mut s = section(title, d);
        if own {
            s = s.row(Row::new("Name", name(d)).private());
        }
        out.push(
            s.row(or("Maker", d.base.maker.as_deref()))
                .row(link_row(all, d))
                .row(driver_row(d))
                .row(state(d)),
        );
    }
    out
}

fn peripherals(all: &Devices) -> Vec<Section> {
    let mut out = Vec::new();
    let bad = all.with_problems();
    if !bad.is_empty() {
        let rows = bad
            .iter()
            .map(|d| {
                let code = d.problem().unwrap_or(0);
                vec![
                    name(d).to_string(),
                    devices::problem_text(code).to_string(),
                    code.to_string(),
                ]
            })
            .collect();
        let columns = vec![
            Column::new("Device"),
            Column::new("What is wrong").fill(),
            Column::new("Code")
                .right()
                .hint("The number Windows' Device Manager gives the problem."),
        ];
        let codes = bad.iter().map(|d| d.problem().map(f64::from));
        let table = device_table(all, &bad, columns, rows).column_keys(2, codes);
        out.push(with_table(Section::new("Devices with a problem"), table));
    }
    let groups: [(&str, Vec<&Device>); 7] = [
        ("Keyboards", all.of(&[class::KEYBOARD])),
        ("Mice and touchpads", all.of(&[class::MOUSE])),
        ("Game controllers", all.game_controllers()),
        (
            "Cameras and scanners",
            all.of(&[class::CAMERA, class::IMAGE]),
        ),
        ("Bluetooth", all.of(&[class::BLUETOOTH])),
        ("Fingerprint and face readers", all.of(&[class::BIOMETRIC])),
        ("Smart card readers", all.of(&[class::SMART_CARD_READER])),
    ];
    for (title, these) in groups {
        if these.is_empty() {
            // The two every PC is asked about; the others are left out without a word.
            if matches!(title, "Keyboards" | "Mice and touchpads") {
                out.push(Section::new(title).row(Row::missing("Devices", "none is connected")));
            }
            continue;
        }
        out.push(with_table(Section::new(title), group(all, &these)));
    }
    out.push(printers(all.printers.as_deref()));
    out.push(usb(all));
    out
}

fn with_table(mut s: Section, table: Table) -> Section {
    s.key = Some(s.title.clone());
    s.table(table)
}

/// Devices of one kind: name, connection, maker, driver.
fn group(all: &Devices, these: &[&Device]) -> Table {
    let rows = these
        .iter()
        .map(|d| {
            let text = |v: Option<&str>| v.unwrap_or("not reported").to_string();
            vec![
                name(d).to_string(),
                text(all.link(d).map(Link::text)),
                text(d.base.maker.as_deref()),
                text(d.base.driver_version.as_deref()),
            ]
        })
        .collect();
    let columns = vec![
        Column::new("Device").fill(),
        Column::new("Connected by"),
        Column::new("Maker"),
        Column::new("Driver"),
    ];
    device_table(all, these, columns, rows)
}

/// Whether a port says where on the network the printer is.
fn port_is_private(port: &str) -> bool {
    let up = port.to_ascii_uppercase();
    let plain = ["USB", "LPT", "COM", "DOT4", "FILE:", "NUL", "PORTPROMPT:"];
    !plain.iter().any(|p| up.starts_with(p))
}

fn printers(all: Option<&[Printer]>) -> Section {
    let Some(all) = all else {
        let why = "Windows' list of them couldn't be read";
        return Section::new("Printers").row(Row::missing("Printers", why));
    };
    if all.is_empty() {
        return Section::new("Printers").row(Row::new("Printers", "none"));
    }
    let on_off = |p: &Printer| {
        let mut words = Vec::new();
        for (is, word) in [
            (p.default, "default"),
            (p.shared, "shared"),
            (p.offline, "set to offline"),
            (p.remote, "on another PC"),
        ] {
            if is {
                words.push(word);
            }
        }
        words.join(", ")
    };
    let text = |v: &Option<String>| v.clone().unwrap_or_else(|| "not reported".into());
    let rows = all
        .iter()
        .map(|p| vec![p.name.clone(), on_off(p), text(&p.driver), text(&p.port)])
        .collect();
    let columns = vec![
        Column::new("Printer").fill(),
        Column::new("Settings"),
        Column::new("Driver"),
        Column::new("Port").hint("Where Windows sends the pages."),
    ];
    let mut table =
        Table::new(columns, rows).icons(vec![
            Some(format!("class:{}", class::PRINT_QUEUE));
            all.len()
        ]);
    for (n, p) in all.iter().enumerate() {
        // "\\server\printer" names another PC.
        if p.name.starts_with(r"\\") {
            table = table.private_cell(n, 0);
        }
        if p.port.as_deref().is_some_and(port_is_private) {
            table = table.private_cell(n, 3);
        }
    }
    with_table(Section::new("Printers"), table)
}

fn usb(all: &Devices) -> Section {
    let these = all.usb();
    if these.is_empty() {
        return Section::new("USB").row(Row::missing("Devices", "none is connected"));
    }
    let rows = these
        .iter()
        .map(|d| {
            let on = d.parent.as_deref().and_then(|p| all.by_id(p));
            let text = |v: Option<String>| v.unwrap_or_else(|| "not reported".into());
            vec![
                name(d).to_string(),
                text(on.map(|p| name(p).to_string())),
                text(devices::usb_ids(d)),
                text(devices::usb_serial(d).map(str::to_string)),
            ]
        })
        .collect();
    let columns = vec![
        Column::new("Device").fill(),
        Column::new("Connected to").hint("The hub or controller it hangs on."),
        Column::new("Ids")
            .hint("The maker's number and the product's, as the USB standard gives them."),
        Column::new("Serial number").private(),
    ];
    let mut table = device_table(all, &these, columns, rows);
    for (n, d) in these.iter().enumerate() {
        let on = d.parent.as_deref().and_then(|p| all.by_id(p));
        if on.is_some_and(|on| personal(all, on)) {
            table = table.private_cell(n, 1);
        }
    }
    with_table(Section::new("USB"), table)
}
