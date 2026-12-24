//! Made-up updates for the tests.

use crate::update::{Class, Device, Driver, Id, Update};

pub fn update(title: &str) -> Update {
    Update {
        id: Id {
            guid: "00000000-0000-4000-8000-000000000001".into(),
            revision: 200,
        },
        title: title.into(),
        class: Class::Update,
        ..Update::default()
    }
}

pub fn driver(title: &str) -> Update {
    Update {
        class: Class::Driver,
        driver: Some(Driver {
            devices: vec![Device {
                instance: r"PCI\VEN_0000&DEV_0001\1".into(),
                name: "Example Network Adapter".into(),
                version: Some("1.0.0.1".into()),
                matched: Some(r"PCI\VEN_0000&DEV_0001".into()),
                provider: Some("Example Devices".into()),
                date: Some("2026-03-14".into()),
            }],
            provider: Some("Example Devices".into()),
            hardware_id: Some(r"pci\ven_0000&dev_0001".into()),
            date: Some("2026-03-14".into()),
            ..Driver::default()
        }),
        ..update(title)
    }
}
