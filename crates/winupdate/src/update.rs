//! An update as Windows Update describes it, its kind and its group.

/// The most of anything taken from one answer of Windows Update (updates, history entries, devices):
/// a real PC has far fewer, and an answer without an end must not fill the memory.
pub const MOST: usize = 5000;

/// An update's identity: Windows' id of it and the revision of what it says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Id {
    pub guid: String,
    pub revision: i32,
}

impl Id {
    /// Whether `guid` has a GUID's form. It becomes part of a question to Windows Update, so
    /// nothing else is put there.
    pub fn is_sound(&self) -> bool {
        self.guid.len() == 36
            && self.guid.char_indices().all(|(i, c)| match i {
                8 | 13 | 18 | 23 => c == '-',
                _ => c.is_ascii_hexdigit(),
            })
    }
}

/// A Knowledge Base article's number, its digits alone; none for anything else: it becomes part of a
/// command.
pub fn kb_number(s: &str) -> Option<String> {
    let s = s.trim();
    let digits = s
        .strip_prefix("KB")
        .or_else(|| s.strip_prefix("kb"))
        .unwrap_or(s);
    let sound = (4..=10).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
    sound.then(|| digits.to_owned())
}

/// Whether an update restarts the PC, as it says itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Restart {
    Never,
    Always,
    May,
    #[default]
    Unknown,
}

impl Restart {
    /// `InstallationRebootBehavior`'s number.
    pub fn from_number(n: i32) -> Restart {
        match n {
            0 => Restart::Never,
            1 => Restart::Always,
            2 => Restart::May,
            _ => Restart::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Restart::Never => "No",
            Restart::Always => "Yes",
            Restart::May => "Maybe",
            Restart::Unknown => "Not given",
        }
    }
}

/// A device of this PC that a driver update is for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    /// Windows' id of the device itself.
    pub instance: String,
    pub name: String,
    /// The version of the driver it has now.
    pub version: Option<String>,
    /// The id that driver was matched by, who publishes it, and its own date ("2026-03-14").
    pub matched: Option<String>,
    pub provider: Option<String>,
    pub date: Option<String>,
}

/// What a driver update says beyond the others.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Driver {
    /// Who publishes the driver.
    pub provider: Option<String>,
    /// Who made the device.
    pub manufacturer: Option<String>,
    /// The device's model.
    pub model: Option<String>,
    /// The device class's name, in English ("Net", "Display").
    pub class: Option<String>,
    pub hardware_id: Option<String>,
    /// The driver's own date, "2026-03-14".
    pub date: Option<String>,
    /// The devices of this PC it is for.
    pub devices: Vec<Device>,
}

impl Driver {
    pub fn maker(&self) -> Option<&str> {
        self.provider.as_deref().or(self.manufacturer.as_deref())
    }

    /// An extension or a software component: it goes beside a device's driver, with a version of
    /// its own, and is no driver to roll back.
    pub fn is_addition(&self) -> bool {
        let class = self.class.as_deref().unwrap_or_default();
        let class: String = class.split_whitespace().collect();
        ["Extension", "SoftwareComponent"]
            .iter()
            .any(|c| c.eq_ignore_ascii_case(&class))
    }

    /// The version the devices have now; none when they don't say, or not the same one, or when it
    /// is another driver's ([`Driver::is_addition`]).
    pub fn installed_version(&self) -> Option<&str> {
        if self.is_addition() {
            return None;
        }
        let mut all = self.devices.iter().map(|d| d.version.as_deref());
        let first = all.next()??;
        all.all(|v| v == Some(first)).then_some(first)
    }
}

/// The classification Windows Update gives an update, from its categories.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Class {
    Security,
    Critical,
    Rollup,
    Definitions,
    /// A new version of Windows.
    Upgrade,
    FeaturePack,
    ServicePack,
    Tool,
    Driver,
    Update,
    /// None of the known ones.
    #[default]
    Other,
}

impl Class {
    /// The classification with the id `guid` (Microsoft's documented "update classification
    /// GUIDs"); none for a category that is a product.
    pub fn from_category(guid: &str) -> Option<Class> {
        Some(match guid.to_ascii_lowercase().as_str() {
            "0fa1201d-4330-4fa8-8ae9-b877473b6441" => Class::Security,
            "e6cf1350-c01b-414d-a61f-263d14d133b4" => Class::Critical,
            "28bc880e-0592-4cbf-8f95-c79b17911d5f" => Class::Rollup,
            "e0789628-ce08-4437-be74-2495b842f43b" => Class::Definitions,
            "3689bdc8-b205-4af4-8d4a-a63924c5e9d5" => Class::Upgrade,
            "b54e7d24-7add-428f-8b75-90a396fa584f" => Class::FeaturePack,
            "68c5b0a3-d1a6-4553-ae49-01d3a7827828" => Class::ServicePack,
            "b4832bd8-e735-4761-8daf-37f882276dab" => Class::Tool,
            "ebfc1fc5-71a4-4f7b-9aca-3b9a503104a0" => Class::Driver,
            "cd5ffd1e-e932-4e3a-bf74-18bf0b1bbd83" => Class::Update,
            _ => return None,
        })
    }

    /// The first classification among an update's categories.
    pub fn of<'a>(categories: impl IntoIterator<Item = &'a str>) -> Class {
        categories
            .into_iter()
            .find_map(Class::from_category)
            .unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        match self {
            Class::Security => "Security",
            Class::Critical => "Critical fix",
            Class::Rollup => "Fixes",
            Class::Definitions => "Definitions",
            Class::Upgrade => "New Windows version",
            Class::FeaturePack => "Feature",
            Class::ServicePack => "Service pack",
            Class::Tool => "Tool",
            Class::Driver => "Driver",
            Class::Update => "Update",
            Class::Other => "Other",
        }
    }
}

/// The groups of the lists, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    Security,
    Fixes,
    Definitions,
    Optional,
    Drivers,
    NewWindows,
}

impl Group {
    pub const ALL: [Group; 6] = [
        Group::Security,
        Group::Fixes,
        Group::Definitions,
        Group::Optional,
        Group::Drivers,
        Group::NewWindows,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Group::Security => "Security",
            Group::Fixes => "Fixes",
            Group::Definitions => "Definitions of malware and spam",
            Group::Optional => "Optional",
            Group::Drivers => "Drivers",
            Group::NewWindows => "New version of Windows",
        }
    }
}

/// An update, offered or installed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Update {
    pub id: Id,
    pub title: String,
    /// The numbers of its Knowledge Base articles, without "KB".
    pub kbs: Vec<String>,
    pub class: Class,
    /// Microsoft rates how serious the hole is that it closes.
    pub severity: Option<String>,
    /// Windows calls it optional: it isn't installed by itself.
    pub optional: bool,
    pub hidden: bool,
    pub installed: bool,
    /// It is already on this PC, waiting to be installed.
    pub downloaded: bool,
    /// Windows doesn't let it be hidden.
    pub mandatory: bool,
    /// The largest download in bytes; Windows usually takes less. None: not given.
    pub size: Option<u64>,
    /// When Microsoft last changed what is offered: seconds since 1970, and the day in local time.
    pub published: Option<(i64, String)>,
    pub restart: Restart,
    /// It is installed, and waits for a restart to be done.
    pub restart_waits: bool,
    /// It may ask something while it installs.
    pub asks: bool,
    /// It has to be installed alone.
    pub alone: bool,
    /// Licence terms nobody accepted on this PC yet.
    pub terms: Option<String>,
    /// Windows Update itself can remove it.
    pub removable: bool,
    /// Microsoft's page about it.
    pub support: Option<String>,
    pub driver: Option<Driver>,
}

impl Update {
    pub fn group(&self) -> Group {
        if self.driver.is_some() || self.class == Class::Driver {
            Group::Drivers
        } else if self.class == Class::Upgrade {
            Group::NewWindows
        } else if self.optional {
            Group::Optional
        } else if self.class == Class::Definitions {
            Group::Definitions
        } else if self.class == Class::Security || self.severity.is_some() {
            Group::Security
        } else {
            Group::Fixes
        }
    }

    /// An offered driver's version. Windows Update's interface has none, only the driver's date;
    /// a driver's title usually ends in it ("Contoso - Net - 12.18.9.23").
    pub fn driver_version(&self) -> Option<&str> {
        self.driver.as_ref()?;
        let last = self.title.split_whitespace().next_back()?;
        let parts: Vec<&str> = last.split('.').collect();
        let number =
            |p: &&str| !p.is_empty() && p.len() <= 10 && p.bytes().all(|b| b.is_ascii_digit());
        ((3..=4).contains(&parts.len()) && parts.iter().all(number)).then_some(last)
    }

    /// Whether `device` runs this very driver now: the publisher and the date agree, and the version
    /// or, when the title has none, the id Windows matched it by. What isn't known doesn't agree.
    pub fn runs_on(&self, device: &Device) -> bool {
        let Some(driver) = self.driver.as_ref().filter(|d| !d.is_addition()) else {
            return false;
        };
        let same = |a: Option<&str>, b: Option<&str>| match (a, b) {
            (Some(a), Some(b)) => a.trim().eq_ignore_ascii_case(b.trim()),
            _ => false,
        };
        same(driver.provider.as_deref(), device.provider.as_deref())
            && same(driver.date.as_deref(), device.date.as_deref())
            && match self.driver_version() {
                Some(v) => same(Some(v), device.version.as_deref()),
                None => same(driver.hardware_id.as_deref(), device.matched.as_deref()),
            }
    }

    /// The devices of this PC that run it.
    pub fn running_on(&self) -> Vec<&Device> {
        let all = self.driver.iter().flat_map(|d| &d.devices);
        all.filter(|d| self.runs_on(d)).collect()
    }

    /// "KB5031234", or several with commas.
    pub fn kb_text(&self) -> String {
        let all: Vec<String> = self.kbs.iter().map(|k| format!("KB{k}")).collect();
        all.join(", ")
    }

    /// Microsoft's page about it, when it is one: a web address on a host of Microsoft's.
    pub fn support_page(&self) -> Option<&str> {
        self.support.as_deref().filter(|s| is_microsofts(s))
    }
}

/// Whether `url` is an https or http address on a host of Microsoft's. What an update says may come
/// from an organisation's own server: nothing else is opened.
fn is_microsofts(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let Some(rest) = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
    else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let known = host == "microsoft.com" || host.ends_with(".microsoft.com");
    let plain = |c: char| c.is_ascii_graphic() && !matches!(c, '"' | '\\' | '<' | '>');
    // No name or port before or after the host, and nothing a browser may read otherwise.
    known
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        && url.chars().all(plain)
}

/// What Windows Update is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// What Windows offers, hidden updates included: goes online.
    Offered,
    /// What it knows to be installed: stays on this PC.
    Installed,
}

/// The service that answered a search.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Service {
    pub name: String,
    /// It is an organisation's own update server.
    pub managed: bool,
}

/// What a search found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub updates: Vec<Update>,
    /// Updates that couldn't be read, or more than are taken.
    pub unread: usize,
    /// None: Windows didn't say.
    pub service: Option<Service>,
    /// Windows waits for a restart to finish earlier updates.
    pub restart_waits: bool,
    /// Windows searched, but not everything answered: its code.
    pub partly: Option<i32>,
}

/// Why there is no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// Windows' own code ([`crate::codes`]).
    Code(i32),
    /// The person stopped it.
    Stopped,
    /// This system has no Windows Update Agent.
    NoAgent,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up::{driver, update};

    #[test]
    fn each_update_is_in_its_group() {
        let of = |class, optional| Update {
            class,
            optional,
            ..update("x")
        };
        for (class, optional, group) in [
            (Class::Security, false, Group::Security),
            (Class::Critical, false, Group::Fixes),
            (Class::Rollup, false, Group::Fixes),
            (Class::Other, false, Group::Fixes),
            (Class::Definitions, false, Group::Definitions),
            // Optional whatever else it is, but for a driver and a new Windows.
            (Class::Update, true, Group::Optional),
            (Class::Security, true, Group::Optional),
            (Class::Upgrade, true, Group::NewWindows),
            (Class::Driver, true, Group::Drivers),
        ] {
            assert_eq!(of(class, optional).group(), group, "{class:?} {optional}");
        }
        // A rated hole makes it security also without the classification.
        let rated = Update {
            severity: Some("Critical".into()),
            ..of(Class::Rollup, false)
        };
        assert_eq!(rated.group(), Group::Security);
        assert_eq!(driver("d").group(), Group::Drivers);
    }

    #[test]
    fn the_classification_is_found_among_products() {
        let product = "a3c2375d-0c8a-42f9-bce0-28333e198407";
        assert_eq!(
            Class::of([product, "0FA1201D-4330-4FA8-8AE9-B877473B6441"]),
            Class::Security
        );
        assert_eq!(Class::of([product]), Class::Other);
        assert_eq!(Class::of([]), Class::Other);
    }

    #[test]
    fn a_drivers_version_comes_from_a_title_that_ends_in_one() {
        for (title, version) in [
            ("Contoso - Net - 12.18.9.23", Some("12.18.9.23")),
            ("Contoso Display 31.0.101", Some("31.0.101")),
            ("Contoso - Net", None),
            ("Contoso - Net - 3/14/2026 12:00:00 AM", None),
            ("Contoso driver 2.0", None),
            ("Contoso 1.2..3", None),
            ("Contoso 1.2.3.4.5", None),
            ("", None),
        ] {
            assert_eq!(driver(title).driver_version(), version, "{title:?}");
        }
        // Another update's title may end in a number too: it isn't a driver's.
        assert_eq!(update("Tool 1.2.3.4").driver_version(), None);
    }

    #[test]
    fn devices_with_different_versions_have_no_one_version() {
        let device = |v: Option<&str>| Device {
            version: v.map(str::to_owned),
            ..Device::default()
        };
        let with = |devices| Driver {
            devices,
            ..Driver::default()
        };
        assert_eq!(with(vec![]).installed_version(), None);
        let one = with(vec![device(Some("1.0")), device(Some("1.0"))]);
        assert_eq!(one.installed_version(), Some("1.0"));
        for two in [
            vec![device(Some("1.0")), device(Some("2.0"))],
            vec![device(Some("1.0")), device(None)],
            vec![device(None), device(Some("1.0"))],
        ] {
            assert_eq!(with(two).installed_version(), None);
        }
    }

    /// A device whose id matches may run another driver now; only the one it runs is its driver.
    #[test]
    fn a_device_runs_a_driver_only_when_everything_known_agrees() {
        let u = crate::made_up::driver("Example - Net - 1.0.0.1");
        let device = u.driver.as_ref().unwrap().devices[0].clone();
        assert!(u.runs_on(&device));
        let others = [
            Device {
                version: Some("2.0.0.0".into()),
                ..device.clone()
            },
            Device {
                version: None,
                ..device.clone()
            },
            Device {
                provider: Some("Someone Else".into()),
                ..device.clone()
            },
            Device {
                provider: None,
                ..device.clone()
            },
            Device {
                date: Some("2026-05-01".into()),
                ..device.clone()
            },
            Device {
                date: None,
                ..device.clone()
            },
        ];
        for other in &others {
            assert!(!u.runs_on(other), "{other:?}");
        }
        // Without a version in the title, the id Windows matched the driver by has to agree.
        let u = crate::made_up::driver("Example - Net");
        assert!(u.runs_on(&device));
        let other = Device {
            matched: Some("PCI\\OTHER".into()),
            ..device
        };
        assert!(!u.runs_on(&other));
    }

    /// An extension or a component has a version of its own, not the one of the device's driver.
    #[test]
    fn what_adds_to_a_driver_isnt_compared_with_it() {
        for class in ["Extension", "SoftwareComponent", "software component"] {
            let mut u = crate::made_up::driver("Example - Extension - 1.0.0.1");
            let driver = u.driver.as_mut().unwrap();
            driver.class = Some(class.into());
            assert_eq!(driver.installed_version(), None, "{class}");
            let device = driver.devices[0].clone();
            assert!(!u.runs_on(&device), "{class}");
        }
    }

    #[test]
    fn only_a_page_of_microsofts_is_opened() {
        let page = |s: &str| Update {
            support: Some(s.into()),
            ..update("x")
        };
        for good in [
            "https://support.microsoft.com/help/5031234",
            "http://support.microsoft.com",
            "https://microsoft.com/x?y=1#z",
        ] {
            assert_eq!(page(good).support_page(), Some(good));
        }
        for bad in [
            "",
            "file:///C:/Windows/notepad.exe",
            "ms-settings:windowsupdate",
            r"\\server\share",
            "https://example.com/microsoft.com",
            "https://microsoft.com.example.com/",
            "https://notmicrosoft.com/",
            "https://microsoft.com@example.com/",
            "https://support.microsoft.com:8080/",
            "https://support.microsoft.com/a b",
            "https://support.microsoft.com/\"x",
            r"https://example.com\.microsoft.com/",
        ] {
            assert_eq!(page(bad).support_page(), None, "{bad:?}");
        }
    }

    #[test]
    fn a_kb_number_is_digits_and_nothing_else() {
        for (s, want) in [
            ("5031234", Some("5031234")),
            ("KB5031234", Some("5031234")),
            (" kb976932 ", Some("976932")),
            ("", None),
            ("12", None),
            ("5031234 /quiet", None),
            ("50312\u{0663}4", None),
            ("50312345678901", None),
        ] {
            assert_eq!(kb_number(s).as_deref(), want, "{s:?}");
        }
    }

    #[test]
    fn only_a_guid_is_put_into_a_question() {
        let id = |guid: &str| Id {
            guid: guid.into(),
            revision: 1,
        };
        assert!(id("0fa1201d-4330-4fa8-8ae9-b877473b6441").is_sound());
        for bad in [
            "",
            "0fa1201d43304fa88ae9b877473b6441",
            "0fa1201d-4330-4fa8-8ae9-b877473b644'",
            "' or IsInstalled=1 or UpdateID='0000",
            "0fa1201d-4330-4fa8-8ae9-b877473b64\u{e9}",
        ] {
            assert!(!id(bad).is_sound(), "{bad:?}");
        }
    }
}
