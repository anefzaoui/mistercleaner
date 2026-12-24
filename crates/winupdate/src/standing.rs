//! What stands before a search: the policies, the service and the Windows version, read from the
//! registry alone. Windows Update isn't asked for any of it.

/// A registry value as far as this page needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Number(u32),
    Text(String),
    Other,
}

/// The keys under HKLM this page reads.
pub const POLICY: &str = r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate";
pub const POLICY_AU: &str = r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU";
pub const SERVICE: &str = r"SYSTEM\CurrentControlSet\Services\wuauserv";

/// Where Windows keeps what a device management service (Intune and its like) set for updates. Beside
/// each value it set stands one of the same name with `_ProviderSet`.
pub const POLICY_MDM: &str = r"SOFTWARE\Microsoft\PolicyManager\current\device\Update";
/// Whether this is a Windows Server.
pub const PRODUCT: &str = r"SYSTEM\CurrentControlSet\Control\ProductOptions";

/// `SERVICE_DISABLED`.
const DISABLED: u32 = 4;

/// Reads a key's values by name; none when the key isn't there; an error when it can't be read.
pub type Read<'a> = &'a dyn Fn(&str) -> Result<Vec<(String, Value)>, String>;

/// How Windows Update is set up on this PC.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Standing {
    /// The update server a policy names, its host alone, when a policy says to use it.
    pub server: Option<String>,
    /// A device management service set policies for updates.
    pub by_service: bool,
    /// A policy puts updates off, by days or by a pause.
    pub puts_off: bool,
    /// A policy keeps the PC on a chosen version of Windows.
    pub holds_version: bool,
    /// A policy takes Windows Update away from the person.
    pub access_off: bool,
    /// A policy keeps the PC from Microsoft's own update service.
    pub no_internet: bool,
    /// A policy leaves drivers out of the updates.
    pub no_drivers: bool,
    /// A policy turns automatic updates off.
    pub no_automatic: bool,
    /// The service is disabled; none: that couldn't be read.
    pub service_off: Option<bool>,
    /// A policy key is there and couldn't be read.
    pub unread: bool,
    /// Windows' version: 6.1 is Windows 7, 6.3 is 8.1.
    pub windows: (u32, u32),
    /// 11 and later.
    pub is_11: bool,
    /// Windows Server, whose support has other dates.
    pub is_server: bool,
}

/// The host of a server's address: "wsus.example.com" of "http://wsus.example.com:8530".
fn host(address: &str) -> Option<String> {
    let rest = address.trim();
    let rest = rest.split_once("://").map_or(rest, |(_, r)| r);
    let rest = rest.split(['/', '?', '#']).next()?;
    // A name before the host is nobody's business.
    let rest = rest.rsplit_once('@').map_or(rest, |(_, r)| r);
    let rest = match rest.strip_prefix('[') {
        Some(six) => six.split(']').next()?,
        None => rest.split(':').next()?,
    };
    let clean: String = rest.chars().filter(|c| !c.is_control()).take(100).collect();
    (!clean.is_empty()).then_some(clean)
}

impl Standing {
    pub fn read(read: Read, windows: (u32, u32), is_11: bool) -> Standing {
        let mut unread = false;
        let mut key = |k: &str| {
            read(k).unwrap_or_else(|_| {
                unread = true;
                Vec::new()
            })
        };
        let (policy, au, mdm) = (key(POLICY), key(POLICY_AU), key(POLICY_MDM));
        let find = |values: &[(String, Value)], name: &str| {
            let of = values.iter().find(|(n, _)| n.eq_ignore_ascii_case(name));
            of.map(|(_, v)| v.clone())
        };
        let on =
            |values: &[(String, Value)], name: &str| find(values, name) == Some(Value::Number(1));
        let server = match find(&policy, "WUServer") {
            Some(Value::Text(s)) if on(&au, "UseWUServer") => host(&s),
            _ => None,
        };
        // Only what the service set itself: the key holds Windows' defaults too.
        let set = |name: &str| {
            on(&mdm, &format!("{name}_ProviderSet"))
                .then(|| find(&mdm, name))
                .flatten()
        };
        let by_service = mdm.iter().any(|(name, v)| {
            name.to_ascii_lowercase().ends_with("_providerset") && *v == Value::Number(1)
        });
        let server = server.or_else(|| match set("UpdateServiceUrl") {
            Some(Value::Text(s)) if s.contains("://") => host(&s),
            _ => None,
        });
        let either = |name: &str| on(&policy, name) || set(name) == Some(Value::Number(1));
        let days = |name: &str| matches!(set(name), Some(Value::Number(n)) if n > 0);
        let puts_off = ["DeferQualityUpdates", "DeferFeatureUpdates"]
            .iter()
            .any(|n| on(&policy, n))
            || ["PauseQualityUpdates", "PauseFeatureUpdates"]
                .iter()
                .any(|n| either(n))
            || [
                "DeferQualityUpdatesPeriodInDays",
                "DeferFeatureUpdatesPeriodInDays",
            ]
            .iter()
            .any(|n| days(n));
        let holds_version = on(&policy, "TargetReleaseVersion")
            || matches!(set("TargetReleaseVersion"), Some(Value::Text(s)) if !s.trim().is_empty());
        let is_server = read(PRODUCT).is_ok_and(|values| {
            matches!(find(&values, "ProductType"),
                Some(Value::Text(kind)) if !kind.eq_ignore_ascii_case("WinNT"))
        });
        let service_off = match read(SERVICE) {
            Ok(values) => match find(&values, "Start") {
                Some(Value::Number(n)) => Some(n == DISABLED),
                _ => None,
            },
            Err(_) => None,
        };
        Standing {
            server,
            by_service,
            puts_off,
            holds_version,
            access_off: on(&policy, "DisableWindowsUpdateAccess") || either("SetDisableUXWUAccess"),
            no_internet: on(&policy, "DoNotConnectToWindowsUpdateInternetLocations"),
            no_drivers: either("ExcludeWUDriversInQualityUpdate"),
            no_automatic: on(&au, "NoAutoUpdate"),
            service_off,
            unread,
            windows,
            is_11,
            is_server,
        }
    }

    /// What the page says about it, the most important first.
    pub fn notices(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(server) = &self.server {
            out.push(format!(
                "This PC is managed: an organisation decides on its updates. It asks the update \
                 server {server}, not Microsoft."
            ));
        } else if self.by_service {
            out.push(
                "This PC is managed: a device management service, such as Microsoft Intune, \
                 decides on its updates."
                    .into(),
            );
        }
        if self.service_off == Some(true) {
            out.push(
                "The Windows Update service is turned off on this PC, so a check can't find \
                 anything."
                    .into(),
            );
        }
        let mut policies = Vec::new();
        if self.access_off {
            policies.push("takes Windows Update away from this PC's users");
        }
        // With a server of its own the PC doesn't ask Microsoft anyway.
        if self.no_internet && self.server.is_none() {
            policies.push("keeps this PC from Microsoft's update service");
        }
        if self.no_drivers {
            policies.push("leaves drivers out of the updates");
        }
        if self.puts_off {
            policies.push("puts updates off");
        }
        if self.holds_version {
            policies.push("keeps this PC on a chosen version of Windows");
        }
        if self.no_automatic {
            policies.push("turns automatic updates off");
        }
        if let Some((last, first)) = policies.split_last() {
            let list = match first {
                [] => (*last).to_owned(),
                _ => format!("{} and {last}", first.join(", ")),
            };
            let who = match self.server.is_some() || self.by_service {
                true => "",
                false => " An organisation may have set it, or a program that changes Windows.",
            };
            out.push(format!("A policy {list}.{who}"));
        }
        if self.unread {
            out.push("Windows didn't let its update policies be read: there may be some.".into());
        }
        out.extend(self.support().map(str::to_owned));
        out
    }

    /// What Microsoft's support of this Windows means for its updates.
    fn support(&self) -> Option<&'static str> {
        match self.windows {
            _ if self.is_server => None,
            (6, 1) => Some(
                "Microsoft ended its support for Windows 7 in January 2020. This page shows what \
                 its update service still answers; no answer, or none newer than that, is usual.",
            ),
            (6, 2 | 3) => Some(
                "Microsoft ended its support for Windows 8.1 in January 2023. This page shows what \
                 its update service still answers; no answer, or none newer than that, is usual.",
            ),
            (10, _) if !self.is_11 => Some(
                "Microsoft ended its support for most editions of Windows 10 in October 2025. \
                 Security updates after that come only to PCs with extended updates.",
            ),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Keys = Vec<(&'static str, Vec<(&'static str, Value)>)>;

    fn read(keys: Keys) -> Standing {
        let of = |k: &str| {
            let found = keys.iter().find(|(name, _)| *name == k);
            let values = found.map(|(_, v)| v.clone()).unwrap_or_default();
            Ok(values.into_iter().map(|(n, v)| (n.to_owned(), v)).collect())
        };
        Standing::read(&of, (10, 0), true)
    }

    fn one() -> Value {
        Value::Number(1)
    }

    #[test]
    fn a_home_pc_has_nothing_to_say() {
        let s = read(vec![(SERVICE, vec![("Start", Value::Number(3))])]);
        assert_eq!(s.service_off, Some(false));
        assert_eq!(s.notices(), Vec::<String>::new());
    }

    #[test]
    fn a_pc_with_an_update_server_is_managed() {
        let server = Value::Text("http://wsus.example.com:8530/".into());
        let s = read(vec![
            (POLICY, vec![("WUServer", server.clone())]),
            (POLICY_AU, vec![("UseWUServer", one())]),
        ]);
        assert_eq!(s.server.as_deref(), Some("wsus.example.com"));
        let said = s.notices().join(" ");
        assert!(said.starts_with("This PC is managed"), "{said}");
        assert!(said.contains("wsus.example.com"), "{said}");
        // Named, but not used: the PC asks Microsoft.
        for au in [vec![], vec![("UseWUServer", Value::Number(0))]] {
            let s = read(vec![
                (POLICY, vec![("WUServer", server.clone())]),
                (POLICY_AU, au),
            ]);
            assert_eq!((s.server.clone(), s.notices()), (None, vec![]));
        }
    }

    #[test]
    fn a_policy_without_a_server_isnt_called_an_organisations() {
        let s = read(vec![
            (
                POLICY,
                vec![
                    ("excludewudriversinqualityupdate", one()),
                    ("SetDisableUXWUAccess", one()),
                ],
            ),
            (POLICY_AU, vec![("NoAutoUpdate", one())]),
        ]);
        assert_eq!(
            s.notices(),
            [
                "A policy takes Windows Update away from this PC's users, leaves drivers out of the \
              updates and turns automatic updates off. An organisation may have set it, or a \
              program that changes Windows."
            ]
        );
    }

    /// Intune and its like leave no server: Windows notes which policies a provider set.
    #[test]
    fn a_pc_a_management_service_looks_after_is_managed() {
        let s = read(vec![(
            POLICY_MDM,
            vec![
                ("DeferQualityUpdatesPeriodInDays", Value::Number(7)),
                ("DeferQualityUpdatesPeriodInDays_ProviderSet", one()),
                ("ExcludeWUDriversInQualityUpdate", one()),
                ("ExcludeWUDriversInQualityUpdate_ProviderSet", one()),
            ],
        )]);
        let said = s.notices().join(" ");
        assert!(said.starts_with("This PC is managed"), "{said}");
        assert!(said.contains("puts updates off"), "{said}");
        assert!(said.contains("leaves drivers out"), "{said}");
        assert!(!said.contains("may have set it"), "{said}");
        // The key alone, with Windows' own defaults in it, says nothing.
        let s = read(vec![(
            POLICY_MDM,
            vec![("DeferQualityUpdatesPeriodInDays", Value::Number(7))],
        )]);
        assert_eq!(s.notices(), Vec::<String>::new());
    }

    /// The server a management service names counts as the one of a group policy does.
    #[test]
    fn a_management_services_own_server_is_named() {
        let with = |url: &str| {
            read(vec![(
                POLICY_MDM,
                vec![
                    ("UpdateServiceUrl", Value::Text(url.into())),
                    ("UpdateServiceUrl_ProviderSet", one()),
                ],
            )])
        };
        let s = with("https://wsus.example.com:8531");
        assert_eq!(s.server.as_deref(), Some("wsus.example.com"));
        // Its default is a word, not an address.
        assert_eq!(with("CorpWSUS").server, None);
    }

    /// Windows Update for Business, set by group policy: said as policies, since a program that
    /// changes Windows sets the same ones.
    #[test]
    fn updates_put_off_by_policy_are_said() {
        let s = read(vec![(
            POLICY,
            vec![
                ("DeferFeatureUpdates", one()),
                ("TargetReleaseVersion", one()),
            ],
        )]);
        assert_eq!(
            s.notices(),
            [
                "A policy puts updates off and keeps this PC on a chosen version of Windows. An \
              organisation may have set it, or a program that changes Windows."
            ]
        );
    }

    /// Windows Server has the same version numbers and other dates.
    #[test]
    fn a_server_isnt_told_the_dates_of_the_others() {
        let of = |kind: &str| {
            let kind = kind.to_owned();
            let read = move |k: &str| {
                let is = k == PRODUCT;
                let value = ("ProductType".to_owned(), Value::Text(kind.clone()));
                Ok(is.then_some(value).into_iter().collect())
            };
            Standing::read(&read, (10, 0), false).notices().len()
        };
        assert_eq!((of("WinNT"), of("ServerNT"), of("LanmanNT")), (1, 0, 0));
    }

    #[test]
    fn a_service_that_is_off_is_said_and_one_not_read_isnt() {
        let s = read(vec![(SERVICE, vec![("Start", Value::Number(4))])]);
        assert!(s.notices()[0].contains("service is turned off"));
        let s = Standing::read(&|_| Err("denied".into()), (10, 0), true);
        assert_eq!(s.service_off, None);
        assert_eq!(s.notices().len(), 1, "{:?}", s.notices());
        assert!(s.notices()[0].contains("there may be some"));
    }

    #[test]
    fn an_old_windows_is_told_what_to_expect() {
        let of = |windows, is_11| {
            let s = Standing::read(&|_| Ok(vec![]), windows, is_11);
            s.notices().join(" ")
        };
        assert!(of((6, 1), false).contains("Windows 7"));
        assert!(of((6, 3), false).contains("Windows 8.1"));
        assert!(of((10, 0), false).contains("Windows 10"));
        assert_eq!(of((10, 0), true), "");
    }

    #[test]
    fn a_server_is_named_by_its_host_alone() {
        for (address, want) in [
            ("https://wsus.example.com", Some("wsus.example.com")),
            ("http://name@wsus:8530/x", Some("wsus")),
            ("wsus", Some("wsus")),
            ("http://[2001:db8::1]:8530", Some("2001:db8::1")),
            ("", None),
            ("http://", None),
        ] {
            assert_eq!(host(address).as_deref(), want, "{address:?}");
        }
    }
}
