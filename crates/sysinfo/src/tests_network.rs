//! The Network page on made-up adapters: documentation addresses only (RFC 5737's 192.0.2.0/24,
//! 198.51.100.0/24 and 203.0.113.0/24, RFC 3849's 2001:db8::/32, RFC 7042's 00-00-5E-00-53-xx).

use std::cell::Cell;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use crate::copy;
use crate::cpu::RegValue;
use crate::live::Live;
use crate::model::{Item, Page, Row, Section, Table, icon};
use crate::network::*;
use crate::network_page::page;
use crate::os::Stamp;
use crate::os_more::Firewall;
use crate::summary::{self, Got};
use crate::testdata::Rng;

const NOW: i64 = 1_800_000_000;
const ETH: &str = "{00000000-0000-0000-0000-0000000000E1}";
const WLAN: &str = "{00000000-0000-0000-0000-0000000000A2}";
const SWITCH: &str = "{00000000-0000-0000-0000-0000000000B3}";
const OFF: &str = "{00000000-0000-0000-0000-0000000000C4}";

fn ip(s: &str) -> IpAddr {
    s.parse().expect("an address")
}

fn addr(s: &str, prefix: u8, origins: (i32, i32), valid: u32, preferred: u32) -> Address {
    Address {
        ip: ip(s),
        prefix,
        prefix_origin: origins.0,
        suffix_origin: origins.1,
        dad: 4,
        valid,
        preferred,
    }
}

/// A PC that a test changes as it needs.
struct Fake {
    build: u32,
    adapters: Option<Vec<Adapter>>,
    interfaces: Option<Vec<Interface>>,
    routes: Vec<Route>,
    neighbours: Vec<Neighbour>,
    wifi: Result<Vec<Wifi>, WifiError>,
    devices: Vec<NetDevice>,
    /// How many times the slow facts were read, and the Wi-Fi's network was asked for.
    slow_reads: Cell<u32>,
    asked: Cell<u32>,
}

impl NetSystem for Fake {
    fn build(&self) -> u32 {
        self.build
    }
    fn now(&self) -> i64 {
        NOW
    }
    fn local(&self, unix: i64) -> Option<Stamp> {
        // Hours and minutes of the day are enough to tell two times apart.
        Some(Stamp {
            year: 2027,
            month: 1,
            day: 15,
            hour: (unix / 3600 % 24) as u8,
            minute: (unix / 60 % 60) as u8,
        })
    }
    fn host_name(&self) -> Option<String> {
        self.slow_reads.set(self.slow_reads.get() + 1);
        Some("marker-host".into())
    }
    fn primary_suffix(&self) -> Option<String> {
        Some("marker-primary.example".into())
    }
    fn params(&self) -> Option<Params> {
        Some(Params {
            node_type: 8,
            routing: false,
            wins_proxy: false,
        })
    }
    fn adapters(&self) -> Option<Vec<Adapter>> {
        self.adapters.clone()
    }
    fn interfaces(&self) -> Option<Vec<Interface>> {
        self.interfaces.clone()
    }
    fn routes(&self) -> Option<Vec<Route>> {
        Some(self.routes.clone())
    }
    fn neighbours(&self) -> Option<Vec<Neighbour>> {
        Some(self.neighbours.clone())
    }
    fn wifi(&mut self, ask: bool) -> Result<Vec<Wifi>, WifiError> {
        if ask {
            self.asked.set(self.asked.get() + 1);
        }
        self.wifi.clone().map(|mut l| {
            for w in &mut l {
                if ask {
                    w.quality = None;
                } else {
                    w.connection = None;
                }
            }
            l
        })
    }
    fn profiles(&self) -> Option<Vec<Profile>> {
        Some(vec![Profile {
            guid: ETH.to_lowercase(),
            name: "marker-profile".into(),
            category: 1,
            connectivity: 0x40,
        }])
    }
    fn devices(&self) -> Option<Vec<NetDevice>> {
        Some(self.devices.clone())
    }
    fn service_proxy(&self) -> Option<Proxy> {
        Some(Proxy::default())
    }
    fn user_proxy(&self) -> Option<Proxy> {
        Some(Proxy {
            detect: true,
            script: Some("http://marker-script.example/proxy.pac".into()),
            server: Some(signed_in("http=http://<someone>@marker-proxy.example:8080")),
            bypass: Some("*.marker-bypass.example".into()),
        })
    }
    fn firewall(&self) -> Vec<Firewall> {
        [false, true, true]
            .map(|on| Firewall {
                on: Some(on),
                by_policy: false,
            })
            .to_vec()
    }
    fn firewall_service(&self) -> Option<bool> {
        Some(true)
    }
    fn reg(&self, key: &str, value: &str) -> Option<RegValue> {
        let eth = key.contains(ETH);
        match value {
            "LeaseObtainedTime" if eth => Some(RegValue::Dword((NOW - 3600) as u32)),
            "LeaseTerminatesTime" if eth => Some(RegValue::Dword((NOW + 3 * 3600) as u32)),
            "DhcpClassId" if eth => Some(RegValue::Str("marker-class".into())),
            _ => None,
        }
    }
}

fn ethernet() -> Adapter {
    Adapter {
        guid: ETH.into(),
        luid: 0x6_0000_1111_0000,
        name: "marker-alias".into(),
        description: "Example Gigabit Adapter".into(),
        mac: vec![0x00, 0x00, 0x5E, 0x00, 0x53, 0x01],
        flags: DDNS | DHCP4 | NETBIOS | IPV4 | IPV6,
        if_type: 6,
        oper: 1,
        mtu: 1500,
        index4: 12,
        index6: 12,
        metric4: 25,
        metric6: 35,
        addresses: vec![
            addr("192.0.2.10", 24, (3, 3), 10_800, 10_800),
            addr("2001:db8::10", 64, (4, 4), 86_400, 14_400),
            addr("2001:db8::abcd", 64, (4, 5), 86_400, 0),
            addr("fd00:db8::10", 64, (4, 4), u32::MAX, u32::MAX),
            addr("fe80::10", 64, (2, 4), u32::MAX, u32::MAX),
        ],
        gateways: vec![ip("192.0.2.1"), ip("fe80::1")],
        dns: vec![ip("192.0.2.53"), ip("2001:db8::53")],
        wins: vec![ip("192.0.2.42")],
        suffix: "marker-suffix.example".into(),
        suffixes: vec!["marker-search.example".into()],
        dhcp4: Some(ip("192.0.2.2")),
        dhcp6: Some(ip("fe80::2")),
        duid: vec![0, 1, 0, 1, 0x2A, 0x2B, 0x2C, 0x2D, 0, 0, 0x5E, 0, 0x53, 1],
        iaid: 100_663_390,
    }
}

fn wireless() -> Adapter {
    Adapter {
        guid: WLAN.into(),
        luid: 0x47_0000_2222_0000,
        name: "Wi-Fi".into(),
        description: "Example Wireless Adapter".into(),
        mac: vec![0x00, 0x00, 0x5E, 0x00, 0x53, 0x02],
        flags: DHCP4 | IPV4 | IPV6,
        if_type: 71,
        oper: 1,
        mtu: 1500,
        index4: 14,
        index6: 14,
        metric4: 45,
        metric6: 45,
        addresses: vec![addr("198.51.100.7", 24, (3, 3), 600, 600)],
        gateways: vec![ip("198.51.100.1")],
        ..Adapter::default()
    }
}

fn virtual_switch() -> Adapter {
    Adapter {
        guid: SWITCH.into(),
        luid: 0x6_0000_3333_0000,
        name: "marker-switch".into(),
        description: "Example Virtual Ethernet Adapter".into(),
        mac: vec![0x00, 0x00, 0x5E, 0x00, 0x53, 0x03],
        flags: IPV4,
        if_type: 6,
        oper: 1,
        index4: 30,
        addresses: vec![addr("203.0.113.1", 28, (1, 1), u32::MAX, u32::MAX)],
        ..Adapter::default()
    }
}

fn unplugged() -> Adapter {
    Adapter {
        guid: OFF.into(),
        luid: 0x6_0000_4444_0000,
        name: "Ethernet 2".into(),
        description: "Example Unplugged Adapter".into(),
        mac: vec![0x00, 0x00, 0x5E, 0x00, 0x53, 0x04],
        flags: DHCP4 | IPV4 | IPV6,
        if_type: 6,
        oper: 2,
        index4: 40,
        ..Adapter::default()
    }
}

fn iface(a: &Adapter, hardware: bool, media: i32) -> Interface {
    Interface {
        luid: a.luid,
        index: a.index4,
        hardware,
        media,
        permanent_mac: a.mac.clone(),
        receive_bps: 1_000_000_000,
        send_bps: 1_000_000_000,
        counters: Counters {
            in_bytes: 3 << 30,
            out_bytes: 1 << 30,
            in_packets: 1_234_567,
            out_packets: 89,
            in_errors: 2,
            ..Counters::default()
        },
        ..Interface::default()
    }
}

fn device(a: &Adapter, instance: &str) -> NetDevice {
    NetDevice {
        guid: a.guid.clone(),
        instance: instance.into(),
        name: a.description.clone(),
        service: Some("exampleservice".into()),
        version: Some("1.2.3.4".into()),
        // 2025-01-02.
        date: Some(133_802_496_000_000_000),
        provider: Some("Example".into()),
        maker: Some("Example Corporation".into()),
        inf: Some("oem1.inf".into()),
        ..NetDevice::default()
    }
}

/// Four adapters: Ethernet and Wi-Fi connected, a virtual switch, an unplugged card; and a
/// disabled one only Device Manager lists.
fn pc() -> Fake {
    let (e, w, v, u) = (ethernet(), wireless(), virtual_switch(), unplugged());
    let disabled = NetDevice {
        guid: "{00000000-0000-0000-0000-0000000000D5}".into(),
        instance: r"PCI\VEN_0000&DEV_0005\5".into(),
        name: "Example Disabled Adapter".into(),
        connection: Some("marker-disabled".into()),
        problem: 22,
        ..NetDevice::default()
    };
    Fake {
        build: 22631,
        interfaces: Some(vec![
            iface(&e, true, 1),
            iface(&w, true, 1),
            iface(&v, false, 1),
            iface(&u, true, 2),
        ]),
        devices: vec![
            device(&e, r"PCI\VEN_0000&DEV_0001\1"),
            device(&w, r"PCI\VEN_0000&DEV_0002\2"),
            device(&v, r"ROOT\VMS_MP\0000"),
            device(&u, r"USB\VID_0000&PID_0004\4"),
            disabled,
        ],
        adapters: Some(vec![v, u, w, e]),
        routes: vec![
            route("0.0.0.0", 0, "192.0.2.1", 0, 2),
            route("192.0.2.0", 24, "0.0.0.0", 256, 1),
            route("224.0.0.0", 4, "0.0.0.0", 256, 1),
            route("::", 0, "fe80::1", 16, 3),
            route("2001:db8::", 64, "::", 256, 3),
        ],
        neighbours: vec![
            Neighbour {
                ip: ip("192.0.2.1"),
                mac: vec![0x00, 0x00, 0x5E, 0x00, 0x53, 0x77],
                index: 12,
                state: 5,
                router: true,
            },
            Neighbour {
                ip: ip("192.0.2.99"),
                mac: vec![],
                index: 12,
                state: 1,
                router: false,
            },
            Neighbour {
                ip: ip("224.0.0.22"),
                mac: vec![0x01, 0x00, 0x5E, 0x00, 0x00, 0x16],
                index: 12,
                state: 6,
                router: false,
            },
            Neighbour {
                ip: ip("192.0.2.255"),
                mac: vec![0xFF; 6],
                index: 12,
                state: 6,
                router: false,
            },
        ],
        wifi: Ok(vec![Wifi {
            guid: WLAN.to_lowercase(),
            state: 1,
            channel: Some(36),
            rssi: Some(-52),
            connection: Some(WifiConnection {
                ssid: b"marker-ssid".to_vec(),
                bssid: [0x00, 0x00, 0x5E, 0x00, 0x53, 0x88],
                phy: 10,
                quality: 96,
                receive_kbps: 1_200_900,
                send_kbps: 960_700,
                secured: true,
                auth: 9,
                cipher: 4,
                frequency_khz: Some(5_180_000),
            }),
            quality: Some(Quality {
                phy: 11,
                percent: 88,
                receive_kbps: 2_400_000,
                send_kbps: 1_200_000,
                links: vec![Link {
                    khz: 5_180_000,
                    dbm: -56,
                }],
            }),
        }]),
        slow_reads: Cell::new(0),
        asked: Cell::new(0),
    }
}

fn route(d: &str, prefix: u8, gateway: &str, metric: u32, origin: i32) -> Route {
    Route {
        destination: ip(d),
        prefix,
        gateway: ip(gateway),
        index: 12,
        metric,
        origin,
        protocol: 3,
    }
}

/// The page's tables, each with its section's title.
fn tables(p: &Page) -> Vec<(&str, &Table)> {
    p.sections
        .iter()
        .flat_map(|s| s.items.iter().map(move |i| (&*s.title, i)))
        .filter_map(|(title, i)| match i {
            Item::Table(t) => Some((title, t)),
            _ => None,
        })
        .collect()
}

/// Rows `t` shows when sorted by column `c`, as the app sorts numbers: those without one last.
fn by_number(t: &Table, c: usize) -> Vec<&str> {
    let mut rows: Vec<usize> = (0..t.rows.len()).collect();
    rows.sort_by(|&a, &b| {
        let key = |r| t.sort_key(r, c).unwrap_or(f64::INFINITY);
        key(a).total_cmp(&key(b))
    });
    rows.iter().map(|&r| &*t.rows[r][c]).collect()
}

/// The tables sort as docs/spec/system-info-tables.md says: numbers and addresses by value,
/// words among them last, and text columns as text.
#[test]
fn the_tables_sort_by_value() {
    let mut f = pc();
    // Addresses on one network, alike in their first 64 bits; and one no longer than another.
    let near = |n: u8| Neighbour {
        ip: ip(&format!("2001:db8::{n:x}")),
        mac: vec![0x00, 0x00, 0x5E, 0x00, 0x53, n],
        index: 12,
        state: 5,
        router: false,
    };
    f.neighbours.extend([near(0x20), near(0x3), near(0x10)]);
    f.routes.extend([
        route("2001:db8::20", 128, "::", 256, 3),
        route("2001:db8::3", 128, "fe80::9", 256, 3),
        route("192.0.2.0", 25, "192.0.2.9", 5, 2),
    ]);
    let p = first(f);
    crate::tests_sort::number_columns_have_their_numbers(&p);
    let all = tables(&p);
    let titles: Vec<&str> = all.iter().map(|(t, _)| *t).collect();
    assert_eq!(titles, ["Routes, IPv4", "Routes, IPv6", "Neighbours"]);
    let (v4, v6, near) = (all[0].1, all[1].1, all[2].1);
    assert_eq!(
        by_number(v4, 0),
        ["0.0.0.0/0", "192.0.2.0/24", "192.0.2.0/25", "224.0.0.0/4"]
    );
    assert_eq!(
        by_number(v4, 1),
        ["192.0.2.1", "192.0.2.9", "on this link", "on this link"]
    );
    assert_eq!(by_number(v4, 3), ["25", "30", "281", "281"]);
    assert_eq!(
        by_number(v6, 0),
        [
            "::/0",
            "2001:db8::/64",
            "2001:db8::3/128",
            "2001:db8::20/128"
        ]
    );
    assert_eq!(
        by_number(near, 0),
        [
            "192.0.2.1",
            "192.0.2.99",
            "2001:db8::3",
            "2001:db8::10",
            "2001:db8::20"
        ]
    );
    for (title, t) in all {
        for (c, col) in t.columns.iter().enumerate() {
            let number = ["Destination", "Gateway", "Metric", "Address"];
            assert_eq!(
                t.is_numeric(c),
                number.contains(&&*col.title),
                "{title}: {}",
                col.title
            );
        }
    }
}

/// Sorted any way, a row keeps its own cells, their numbers, and what is hidden of it.
#[test]
fn a_rows_details_stay_with_it_when_sorted() {
    let p = first(pc());
    let mut sorted = p.clone();
    for s in &mut sorted.sections {
        for i in &mut s.items {
            let Item::Table(t) = i else { continue };
            let own = t.clone();
            let order: Vec<usize> = (0..own.rows.len()).rev().collect();
            *t = own.reordered(&order);
            for (place, &r) in order.iter().enumerate() {
                assert_eq!(t.rows[place], own.rows[r]);
                for c in 0..own.columns.len() {
                    assert_eq!(t.sort_key(place, c), own.sort_key(r, c));
                    assert_eq!(t.is_private(place, c), own.is_private(r, c));
                }
            }
        }
    }
    let copied = copy::page_text(&sorted, true);
    for m in IDENTIFYING {
        assert!(!copied.contains(m), "a sorted copy shows {m}:\n{copied}");
    }
    let lines = |t: &str| {
        let mut l: Vec<String> = t.lines().map(str::to_string).collect();
        l.sort();
        l
    };
    assert_eq!(
        lines(&copied).len(),
        lines(&copy::page_text(&p, true)).len()
    );
}

/// Windows says "manual" (0) of its own routes too: they aren't shown as set by hand.
#[test]
fn a_route_says_who_made_it() {
    for (origin, protocol, says) in [
        (0, 2, "Windows"),
        (1, 2, "Windows"),
        (0, 3, "DHCP or by hand"),
        (2, 3, "DHCP"),
        (3, 3, "the router"),
        (0, 13, "a routing protocol"),
        (0, 99, "unknown"),
        (-1, 0, "unknown"),
    ] {
        assert_eq!(route_from(origin, protocol), says, "{origin} {protocol}");
    }
}

fn first(f: Fake) -> Page {
    let s = Reader::new(f).sample(Duration::ZERO);
    page(Got::Read(&s), None)
}

fn text(p: &Page) -> String {
    copy::page_text(p, false)
}

fn section<'a>(p: &'a Page, title: &str) -> &'a Section {
    p.sections
        .iter()
        .find(|s| s.title.contains(title))
        .unwrap_or_else(|| panic!("no section {title:?} in:\n{}", text(p)))
}

fn rows<'a>(s: &'a Section, label: &str) -> Vec<&'a Row> {
    s.items
        .iter()
        .filter_map(|i| match i {
            Item::Row(r) if r.label == label => Some(r),
            _ => None,
        })
        .collect()
}

fn value<'a>(s: &'a Section, label: &str) -> &'a str {
    match rows(s, label)[..] {
        [r] => &r.value,
        ref l => panic!("{} rows {label:?} in {:?}", l.len(), s.title),
    }
}

// ---- The decoders ----

#[test]
fn a_prefix_length_gives_its_subnet_mask() {
    for (p, m) in [
        (0, [0, 0, 0, 0]),
        (8, [255, 0, 0, 0]),
        (20, [255, 255, 240, 0]),
        (24, [255, 255, 255, 0]),
        (32, [255; 4]),
        // Past the end (a damaged answer) is the whole address, never a panic.
        (200, [255; 4]),
    ] {
        assert_eq!(subnet_mask(p), Ipv4Addr::from(m), "/{p}");
    }
}

#[test]
fn an_ipv6_address_says_its_kind() {
    for (a, suffix, want) in [
        ("2001:db8::1", 4, "global"),
        ("2001:db8::1", 5, "temporary"),
        ("fe80::1", 5, "link-local"),
        ("fd12:3456::1", 4, "unique local"),
        ("fec0::1", 4, "site-local"),
        ("2002:c000:201::1", 4, "6to4"),
        ("2001:0:c000:201::1", 4, "Teredo"),
        ("::1", 1, "loopback"),
    ] {
        assert_eq!(v6_kind(&addr(a, 64, (4, suffix), 1, 1)), want, "{a}");
    }
}

#[test]
fn node_types_read_as_ipconfig_names_them() {
    assert_eq!(node_type(1), Some("Broadcast"));
    assert_eq!(node_type(2), Some("Peer-to-peer"));
    assert_eq!(node_type(4), Some("Mixed"));
    assert_eq!(node_type(8), Some("Hybrid"));
    assert_eq!(node_type(0), None);
}

#[test]
fn an_adapters_kind_comes_from_its_type_and_its_device() {
    let e = ethernet();
    let (real, made) = (iface(&e, true, 1), iface(&e, false, 1));
    assert_eq!(kind(&e, Some(&real), None), Kind::Ethernet);
    assert_eq!(kind(&e, Some(&made), None), Kind::Virtual);
    // A made-up device says so by where it is attached, whatever its driver claims.
    let d = device(&e, r"ROOT\NET\0000");
    assert_eq!(kind(&e, Some(&real), Some(&d)), Kind::Virtual);
    let bt = Interface {
        medium: 10,
        ..real.clone()
    };
    assert_eq!(kind(&e, Some(&bt), None), Kind::Bluetooth);
    let of = |if_type: u32, description: &str| Adapter {
        if_type,
        description: description.into(),
        ..ethernet()
    };
    assert_eq!(kind(&of(71, "x"), Some(&real), None), Kind::Wifi);
    assert_eq!(kind(&of(71, "x"), Some(&made), None), Kind::Virtual);
    assert_eq!(kind(&of(243, "x"), Some(&real), None), Kind::Mobile);
    assert_eq!(kind(&of(23, "x"), None, None), Kind::Vpn);
    assert_eq!(kind(&of(24, "x"), None, None), Kind::Loopback);
    assert_eq!(kind(&of(131, "x"), None, None), Kind::Tunnel);
    assert_eq!(kind(&of(53, "WireGuard Tunnel"), None, None), Kind::Vpn);
    let tap = of(6, "TAP-Windows Adapter V9");
    assert_eq!(kind(&tap, Some(&made), None), Kind::Vpn);
}

#[test]
fn hardware_addresses_read_as_windows_writes_them() {
    let m = [0x00, 0x00, 0x5E, 0x00, 0x53, 0xAF];
    assert_eq!(mac(&m).as_deref(), Some("00-00-5E-00-53-AF"));
    assert_eq!(mac(&[]), None);
    assert_eq!(mac(&[0; 6]), None);
    assert_eq!(duid_kind(&[0, 1, 0, 1]), Some("hardware address and time"));
    assert_eq!(duid_kind(&[0, 3, 0, 1]), Some("hardware address"));
    assert_eq!(duid_kind(&[0, 4]), Some("UUID"));
    assert_eq!(duid_kind(&[0]), None);
}

/// `<name>` in an address as a name and a made-up password. No whole address with a sign-in is
/// written here, so the scan for leaked passwords has none to find.
fn signed_in(address: &str) -> String {
    address.replace('<', "").replace('>', ":secret")
}

/// A proxy setting can hold a name and a password: they are never shown, even unmasked.
#[test]
fn the_sign_in_of_a_proxy_is_left_out() {
    for (raw, want) in [
        ("proxy.example:8080", "proxy.example:8080"),
        ("<me>@proxy.example:8080", "proxy.example:8080"),
        ("http://<me>@proxy.example", "http://proxy.example"),
        ("<me>=@proxy.example", "proxy.example"),
        (
            "http=http://<a>@one.example:1;https=c@two.example:2",
            "http=http://one.example:1;https=two.example:2",
        ),
        ("http://<a>@ss@one.example/x@y", "http://one.example/x@y"),
        ("http://<a>/w@one.example", "http://one.example"),
        // An address in a script's path stays, and a password with '#' or '?' goes.
        (
            "http://one.example/p.pac?u=x@y.example",
            "http://one.example/p.pac?u=x@y.example",
        ),
        ("http://<a>#w@one.example/", "http://one.example/"),
    ] {
        assert_eq!(without_sign_in(&signed_in(raw)), want, "{raw}");
    }
}

/// WinHTTP's list is "separated by semicolons or whitespace": each server loses its own
/// sign-in, and none is lost.
#[test]
fn every_server_of_a_proxy_list_loses_its_sign_in() {
    for sep in [";", " ", "\t", "\r\n", "; ", ",", " ; "] {
        for (raw, want) in [
            (
                ["http://<a>@one.example:1", "https://<b>@two.example:2"],
                ["http://one.example:1", "https://two.example:2"],
            ),
            (
                ["http=<a>@one.example:1", "https=<b>@two.example:2"],
                ["http=one.example:1", "https=two.example:2"],
            ),
            (
                ["http=http://<a>@one.example", "socks=<b>@two.example"],
                ["http=http://one.example", "socks=two.example"],
            ),
            (
                ["one.example:1", "http://<b>@two.example:2"],
                ["one.example:1", "http://two.example:2"],
            ),
            (
                ["one.example:1", "two.example:2"],
                ["one.example:1", "two.example:2"],
            ),
        ] {
            let raw = signed_in(&raw.join(sep));
            assert_eq!(without_sign_in(&raw), want.join(sep), "{raw:?}");
        }
    }
}

/// A password can hold a separator. What stands before an '@' with no scheme of its own may
/// be the start of one, so it is hidden: too much rather than a password. (A '+' here is a ':',
/// so that no address in this file reads as one with a password.)
#[test]
fn a_password_with_a_separator_in_it_stays_hidden() {
    for sep in [";", " ", "\t", ","] {
        for (raw, want) in [
            ("http://<a>~part@one.example:1", "[hidden]~one.example:1"),
            ("<a>~part@one.example", "[hidden]~one.example"),
            (
                "http://<a>~more~part@one.example",
                "[hidden]~[hidden]~one.example",
            ),
            ("http://a+12~part@one.example", "[hidden]~one.example"),
            ("http://a+12~x=part@one.example", "[hidden]~one.example"),
            (
                "https=two.example:2~http://<a>~part@one.example",
                "https=two.example:2~[hidden]~one.example",
            ),
            // Cut short, with no server left to show.
            ("http://<a>", "[hidden]"),
        ] {
            let raw = signed_in(raw).replace('+', ":").replace('~', sep);
            let got = without_sign_in(&raw);
            assert_eq!(got, want.replace('~', sep), "{raw:?}");
            assert!(!got.contains("secret") && !got.contains("part"), "{got:?}");
        }
    }
    // An IPv6 server is one, with or without a port.
    for v in [
        "[2001:db8::1]:8080",
        "http://[2001:db8::1]",
        "[2001:db8::1]",
    ] {
        assert_eq!(without_sign_in(v), v);
    }
}

/// `WLAN_REALTIME_CONNECTION_QUALITY` as Windows lays it out: six numbers, then the links.
fn quality_bytes(phy: u32, percent: u32, links: &[(u32, i32)]) -> Vec<u8> {
    let mut b = Vec::new();
    for n in [
        phy,
        percent,
        2_400_000,
        1_200_000,
        u32::from(links.len() > 1),
        links.len() as u32,
    ] {
        b.extend(n.to_le_bytes());
    }
    for &(frequency, dbm) in links {
        b.extend([1, 0xAA, 0xAA, 0xAA]);
        b.extend(frequency.to_le_bytes());
        b.extend(80u32.to_le_bytes());
        b.extend(dbm.to_le_bytes());
        // Its set of rates: a length and 126 of them.
        b.extend([0; 4 + 126 * 2]);
    }
    b
}

#[test]
fn a_wifi_connections_quality_is_read_link_by_link() {
    let link = |khz, dbm| Link { khz, dbm };
    let two = quality(&quality_bytes(
        11,
        90,
        &[(5_180_000, -50), (5_975_000, -61)],
    ))
    .unwrap();
    assert_eq!(
        two,
        Quality {
            phy: 11,
            percent: 90,
            receive_kbps: 2_400_000,
            send_kbps: 1_200_000,
            links: vec![link(5_180_000, -50), link(5_975_000, -61)],
        }
    );
    // The field is named for MHz and documented in kHz: either is understood.
    let mhz = quality(&quality_bytes(10, 90, &[(5180, -50)])).unwrap();
    assert_eq!(mhz.links, [link(5_180_000, -50)]);
    // A count larger than the memory given, and memory cut short.
    let mut b = quality_bytes(10, 90, &[(5180, -50)]);
    b[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(quality(&b).unwrap().links.len(), 1);
    assert_eq!(quality(&b[..100]).unwrap().links.len(), 0);
    assert_eq!(quality(&b[..23]), None);
    assert_eq!(quality(&[]), None);
}

#[test]
fn wifi_numbers_read_as_people_know_them() {
    assert_eq!(band(2_412_000), Some("2.4 GHz"));
    assert_eq!(band(5_180_000), Some("5 GHz"));
    assert_eq!(band(5_955_000), Some("6 GHz"));
    assert_eq!(band(60_480_000), Some("60 GHz"));
    assert_eq!(band(1), None);
    for (khz, ch) in [
        (2_412_000, 1),
        (2_472_000, 13),
        (2_484_000, 14),
        (5_180_000, 36),
        (5_825_000, 165),
        (5_955_000, 1),
        (6_415_000, 93),
    ] {
        assert_eq!(channel(khz), Some(ch), "{khz}");
    }
    assert_eq!(channel(0), None);
    assert_eq!(phy(7), Some("Wi-Fi 4 (802.11n)"));
    assert_eq!(phy(8), Some("Wi-Fi 5 (802.11ac)"));
    assert_eq!(phy(10), Some("Wi-Fi 6 (802.11ax)"));
    assert_eq!(phy(11), Some("Wi-Fi 7 (802.11be)"));
    assert_eq!(phy(99), None);
    let sec = |secured, auth| {
        security(&WifiConnection {
            secured,
            auth,
            ..WifiConnection::default()
        })
    };
    assert_eq!(sec(false, 1), "open (no password, nothing encrypted)");
    assert_eq!(sec(true, 7), "WPA2-Personal");
    assert_eq!(sec(true, 9), "WPA3-Personal");
    assert_eq!(sec(true, 11), "WPA3-Enterprise");
    assert_eq!(sec(true, 10), "Enhanced Open (OWE)");
    assert_eq!(sec(true, 77), "unknown (77)");
    assert_eq!(cipher(4), Some("AES (CCMP)"));
    assert_eq!(cipher(9), Some("AES-256 (GCMP)"));
    assert_eq!(ssid("Café".as_bytes()).as_deref(), Some("Café"));
    assert_eq!(ssid(&[]), None);
}

/// Addresses that are the same on every PC need no hiding; any other does.
#[test]
fn only_everyones_addresses_stay_when_hidden() {
    for (a, p) in [
        ("0.0.0.0", 0),
        ("127.0.0.0", 8),
        ("127.0.0.1", 32),
        ("224.0.0.0", 4),
        ("255.255.255.255", 32),
        ("::", 0),
        ("::1", 128),
        ("fe80::", 64),
        ("ff00::", 8),
    ] {
        assert!(everyones(ip(a), p), "{a}/{p}");
    }
    for (a, p) in [
        ("192.0.2.0", 24),
        ("10.0.0.0", 8),
        ("0.0.0.0", 1),
        ("fe80::1", 128),
        ("2001:db8::", 32),
        ("ff02::1:ff00:10", 128),
    ] {
        assert!(!everyones(ip(a), p), "{a}/{p}");
    }
}

#[test]
fn a_search_list_is_split_as_windows_writes_it() {
    assert_eq!(
        search_list("a.example, b.example;c.example"),
        ["a.example", "b.example", "c.example"]
    );
    assert!(search_list(" , ").is_empty());
}

// ---- The reader ----

#[test]
fn rates_come_from_two_samples_and_a_restarted_counter_gives_none() {
    let mut r = Reader::new(pc());
    let luid = ethernet().luid;
    assert!(r.sample(Duration::ZERO).rates.is_empty());
    r.sys.interfaces.as_mut().unwrap()[0].counters.in_bytes += 2_000_000;
    r.sys.interfaces.as_mut().unwrap()[0].counters.out_bytes += 500_000;
    let s = r.sample(Duration::from_secs(2));
    assert_eq!(
        (s.rates[&luid].receive, s.rates[&luid].send),
        (1_000_000.0, 250_000.0)
    );
    // The driver was reloaded: its counts start again.
    r.sys.interfaces.as_mut().unwrap()[0].counters = Counters::default();
    let s = r.sample(Duration::from_secs(3));
    assert_eq!((s.rates[&luid].receive, s.rates[&luid].send), (0.0, 0.0));
    assert_eq!(s.rates[&luid].received, [1_000_000.0, 0.0]);
    for n in 4..100 {
        r.sample(Duration::from_secs(n));
    }
    let s = r.sample(Duration::from_secs(100));
    assert_eq!(s.rates[&luid].received.len(), HISTORY);
    // Back after a while away: measured anew.
    assert!(r.sample(Duration::from_secs(200)).rates.is_empty());
}

#[test]
fn slow_facts_are_read_again_when_an_address_changes_or_after_a_while() {
    let mut r = Reader::new(pc());
    for n in 0..5 {
        r.sample(Duration::from_secs(n));
    }
    assert_eq!(r.sys.slow_reads.get(), 1);
    r.sys.adapters.as_mut().unwrap()[3].addresses.remove(0);
    r.sample(Duration::from_secs(5));
    assert_eq!(r.sys.slow_reads.get(), 2);
    r.sample(Duration::from_secs(6) + SLOW_EVERY);
    assert_eq!(r.sys.slow_reads.get(), 3);
}

/// From Windows 11 24H2 on, asking for the network or the access point brings up a question
/// about the PC's location: Mister Cleaner never makes those calls there.
#[test]
fn wifi_never_asks_for_the_location() {
    let mut r = Reader::new(pc());
    r.sample(Duration::ZERO);
    assert_eq!(r.sys.asked.get(), 1);
    let mut r = Reader::new(Fake {
        build: WIFI_ASKS_LOCATION,
        ..pc()
    });
    let s = r.sample(Duration::ZERO);
    assert_eq!(r.sys.asked.get(), 0);
    let p = page(Got::Read(&s), None);
    let w = section(&p, "Example Wireless Adapter");
    let name = rows(w, "Wi-Fi network")[0];
    assert!(
        name.missing && name.value.contains("location"),
        "{}",
        name.value
    );
    // What needs no location still shows, from the connection's quality.
    for (label, want) in [
        ("Wi-Fi signal", "88 % (-52 dBm)"),
        ("Wi-Fi channel", "36 (5 GHz)"),
        ("Wi-Fi standard", "Wi-Fi 7 (802.11be)"),
        ("Wi-Fi rate", "2.4 Gbit/s receiving, 1.2 Gbit/s sending"),
    ] {
        assert_eq!(value(w, label), want, "{label}");
    }
    for label in ["Wi-Fi access point", "Wi-Fi security"] {
        let r = rows(w, label)[0];
        assert!(r.missing && r.value.contains("location"), "{}", r.value);
    }
    assert!(rows(w, "Wi-Fi links").is_empty());
}

/// Where Windows gives no quality either, the reason isn't the location.
#[test]
fn wifi_without_its_quality_says_a_true_reason() {
    let mut f = Fake {
        build: WIFI_ASKS_LOCATION,
        ..pc()
    };
    f.wifi.as_mut().unwrap()[0].quality = None;
    let p = first(f);
    let w = section(&p, "Wireless");
    for label in ["Wi-Fi standard", "Wi-Fi rate"] {
        let r = rows(w, label)[0];
        assert!(r.missing && !r.value.contains("location"), "{}", r.value);
    }
    assert_eq!(value(w, "Wi-Fi signal"), "-52 dBm");
    assert_eq!(value(w, "Wi-Fi channel"), "36");
}

/// Wi-Fi 7 can use several radio links at once: each has its channel and signal.
#[test]
fn a_wifi_connection_over_two_links_shows_both() {
    let mut f = Fake {
        build: WIFI_ASKS_LOCATION,
        ..pc()
    };
    let w = &mut f.wifi.as_mut().unwrap()[0];
    w.quality.as_mut().unwrap().links.push(Link {
        khz: 5_975_000,
        dbm: -61,
    });
    let p = first(f);
    assert_eq!(
        value(section(&p, "Wireless"), "Wi-Fi links"),
        "5 GHz, channel 36, -56 dBm; 6 GHz, channel 5, -61 dBm"
    );
}

// ---- The page ----

#[test]
fn a_connected_adapter_shows_every_field() {
    let p = first(pc());
    let e = section(&p, "Example Gigabit Adapter");
    assert_eq!(e.title, "Ethernet: Example Gigabit Adapter");
    assert!(!e.closed);
    assert_eq!(
        e.item_icon.as_deref(),
        Some(&*icon::device(r"PCI\VEN_0000&DEV_0001\1"))
    );
    for (label, want) in [
        ("Name", "marker-alias"),
        ("Network", "marker-profile"),
        ("Network type", "Private, firewall on"),
        ("Link speed", "1 Gbit/s"),
        ("Received", "3 GB in 1,234,567 packets"),
        ("Sent", "1 GB in 89 packets"),
        ("Errors", "2 receiving, 0 sending"),
        ("Discarded", "0 receiving, 0 sending"),
        ("MAC address", "00-00-5E-00-53-01"),
        ("Media", "connected"),
        ("MTU", "1500 bytes"),
        ("Interface index", "12"),
        ("Metric", "25 (IPv4), 35 (IPv6)"),
        ("GUID", ETH),
        ("LUID", "0x0006000011110000"),
        (
            "IPv4 address",
            "192.0.2.10/24, mask 255.255.255.0, from DHCP",
        ),
        ("IPv4 gateway", "192.0.2.1"),
        ("DHCP", "on"),
        ("DHCP server", "192.0.2.2"),
        ("DHCP lease from", "2027-01-15 07:00"),
        ("DHCP lease until", "2027-01-15 11:00 (3 h 0 min left)"),
        ("DHCP class ID", "marker-class"),
        ("Automatic IPv4 address", "allowed"),
        (
            "IPv6 global address",
            "2001:db8::10/64, valid 1 day 0 h 0 min, preferred 4 h 0 min",
        ),
        (
            "IPv6 temporary address",
            "2001:db8::abcd/64, valid 1 day 0 h 0 min, no longer preferred",
        ),
        (
            "IPv6 unique local address",
            "fd00:db8::10/64, no time limit",
        ),
        ("IPv6 link-local address", "fe80::10%12/64, no time limit"),
        ("IPv6 gateway", "fe80::1%12"),
        ("DHCPv6 server", "fe80::2%12"),
        ("DHCPv6 IAID", "100663390"),
        (
            "DHCPv6 client DUID",
            "00-01-00-01-2A-2B-2C-2D-00-00-5E-00-53-01 (hardware address and time)",
        ),
        ("DNS servers", "192.0.2.53, 2001:db8::53"),
        ("DNS suffix", "marker-suffix.example"),
        ("DNS suffixes searched", "marker-search.example"),
        ("DNS registration", "on"),
        ("WINS servers", "192.0.2.42"),
        ("NetBIOS over TCP/IP", "on (as DHCP or Windows decides)"),
        ("Driver", "exampleservice (oem1.inf)"),
        ("Driver version", "1.2.3.4"),
        ("Driver date", "2025-01-02"),
        ("Driver provider", "Example"),
        ("Maker", "Example Corporation"),
    ] {
        assert_eq!(value(e, label), want, "{label}");
    }
    // Rates need a second sample.
    assert!(rows(e, "Receiving")[0].missing);
}

#[test]
fn rates_show_with_their_share_of_the_link_and_a_graph() {
    let mut r = Reader::new(pc());
    r.sample(Duration::ZERO);
    r.sys.interfaces.as_mut().unwrap()[0].counters.in_bytes += 12_500_000;
    r.sample(Duration::from_secs(1));
    r.sys.interfaces.as_mut().unwrap()[0].counters.in_bytes += 25_000_000;
    let s = r.sample(Duration::from_secs(2));
    // The live sample wins over the first read.
    let live = Live {
        network: Some(Arc::new(s)),
        ..Live::default()
    };
    let old = Reader::new(pc()).sample(Duration::ZERO);
    let p = page(Got::Read(&old), Some(&live));
    let e = section(&p, "Example Gigabit Adapter");
    let now = rows(e, "Receiving")[0];
    assert_eq!(now.value, "23.8 MB/s (20 % of the link)");
    assert_eq!(now.bar, Some(0.2));
    let minute = rows(e, "Receiving, last minute")[0];
    assert_eq!(minute.value, "at most 23.8 MB/s");
    assert_eq!(minute.trend, [0.5, 1.0]);
}

#[test]
fn a_wifi_adapter_shows_its_connection() {
    let p = first(pc());
    let w = section(&p, "Example Wireless Adapter");
    for (label, want) in [
        ("Wi-Fi network", "marker-ssid"),
        ("Wi-Fi access point", "00-00-5E-00-53-88"),
        ("Wi-Fi signal", "96 % (-52 dBm)"),
        ("Wi-Fi channel", "36 (5 GHz)"),
        ("Wi-Fi standard", "Wi-Fi 6 (802.11ax)"),
        ("Wi-Fi security", "WPA3-Personal, AES (CCMP)"),
        ("Wi-Fi rate", "1.2 Gbit/s receiving, 961 Mbit/s sending"),
    ] {
        assert_eq!(value(w, label), want, "{label}");
    }
    assert_eq!(rows(w, "Wi-Fi signal")[0].bar, Some(0.96));
    // A cable's adapter has no such rows.
    assert!(!text(&first(pc())).contains("Wi-Fi password"));
    assert!(rows(section(&p, "Gigabit"), "Wi-Fi signal").is_empty());
}

#[test]
fn wifi_says_why_it_has_no_details() {
    for (e, want) in [
        (WifiError::Stopped, "Windows' Wi-Fi service isn't running"),
        (WifiError::Missing, "Windows has no Wi-Fi support installed"),
        (WifiError::Failed(5), "Windows didn't answer (error 5)"),
    ] {
        let p = first(Fake {
            wifi: Err(e),
            ..pc()
        });
        let r = rows(section(&p, "Wireless"), "Wi-Fi network")[0].clone();
        assert!(r.missing);
        assert_eq!(r.value, want);
    }
}

/// With no server set, a script or automatic detection can still choose a proxy: the row
/// doesn't say it connects directly then.
#[test]
fn your_proxy_says_what_is_set() {
    let row = |detect: bool, script: Option<&str>| {
        let mut s = Reader::new(pc()).sample(Duration::ZERO);
        Arc::get_mut(&mut s.slow).unwrap().user_proxy = Some(Proxy {
            detect,
            script: script.map(str::to_string),
            ..Proxy::default()
        });
        let p = page(Got::Read(&s), None);
        value(section(&p, "Proxy"), "Your proxy").to_string()
    };
    let script = Some("http://one.example/p.pac");
    assert_eq!(row(false, None), "none: connects directly");
    assert_eq!(row(true, None), "none fixed: automatic detection decides");
    assert_eq!(row(false, script), "none fixed: the proxy script decides");
    assert_eq!(
        row(true, script),
        "none fixed: automatic detection, then the proxy script decide"
    );
}

/// Connected adapters come first and open, the one Windows prefers on top; the rest wait folded
/// under a count, a disabled one with them.
#[test]
fn other_adapters_are_folded_with_a_count() {
    let p = first(pc());
    let at = |t: &str| p.sections.iter().position(|s| s.title.contains(t)).unwrap();
    assert!(at("Gigabit") < at("Wireless") && at("Wireless") < at("3 more adapters"));
    let o = section(&p, "more adapters");
    assert_eq!(
        o.title,
        "3 more adapters (1 virtual, 1 disconnected, 1 disabled)"
    );
    assert!(o.closed);
    let names: Vec<&str> = rows(o, "Adapter")
        .iter()
        .map(|r| r.value.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "Example Virtual Ethernet Adapter (Virtual, connected)",
            "Example Unplugged Adapter (Ethernet, disconnected)",
            "Example Disabled Adapter (disabled)",
        ]
    );
    assert!(rows(o, "Adapter").iter().all(|r| r.icon.is_some()));
}

/// A virtual switch that carries the PC's own connection (it has a gateway) is one to see.
#[test]
fn a_virtual_adapter_with_a_gateway_is_shown_open() {
    let mut f = pc();
    f.adapters.as_mut().unwrap()[0].gateways = vec![ip("203.0.113.14")];
    let p = first(f);
    assert!(!section(&p, "Virtual: Example Virtual").closed);
    assert_eq!(
        section(&p, "more adapter").title,
        "2 more adapters (1 disconnected, 1 disabled)"
    );
}

#[test]
fn a_disconnected_adapter_says_so() {
    let mut f = pc();
    f.adapters = Some(vec![unplugged()]);
    f.devices = vec![device(&unplugged(), r"USB\VID_0000&PID_0004\4")];
    let p = first(f);
    let o = section(&p, "more adapter");
    assert_eq!(o.title, "1 more adapter (1 disconnected)");
    assert_eq!(value(o, "Media"), "disconnected: no cable or network");
    for label in [
        "Link speed",
        "IPv4 address",
        "IPv4 gateway",
        "DHCP server",
        "DNS servers",
    ] {
        assert!(rows(o, label)[0].missing, "{label}");
        assert!(!rows(o, label)[0].value.is_empty(), "{label}");
    }
}

/// A card that serves a virtual switch has no TCP/IP of its own, and Windows' list of
/// adapters leaves it out: it is on the page all the same. What Windows makes itself isn't.
#[test]
fn a_card_without_tcpip_is_never_missing() {
    let mut f = pc();
    let card = |n: u8, instance: &str| NetDevice {
        guid: format!("{{card-{n}}}"),
        instance: instance.into(),
        name: format!("Example Card {n}"),
        connection: Some("marker-card".into()),
        ..NetDevice::default()
    };
    f.devices.push(card(1, r"PCI\VEN_0000&DEV_0009\9"));
    f.devices.push(card(2, r"SWD\MSRRAS\MS_EXAMPLE"));
    f.devices.push(card(3, r"root\kdnic\0000"));
    // One Windows gives no connection for at all.
    f.devices.push(NetDevice {
        guid: String::new(),
        ..card(4, r"USB\VID_0000&PID_0010\1")
    });
    let mut unanswered = pc();
    unanswered.devices = f.devices.clone();
    unanswered.adapters = None;
    let p = first(f);
    let o = section(&p, "more adapters");
    assert_eq!(
        o.title,
        "5 more adapters (1 virtual, 1 disconnected, 1 disabled, 2 not used by TCP/IP)"
    );
    let all = text(&p);
    assert!(all.contains("Example Card 1 (not used by TCP/IP)"), "{all}");
    assert!(all.contains("Example Card 4 (not used by TCP/IP)"), "{all}");
    assert!(!all.contains("Example Card 2") && !all.contains("Example Card 3"));
    assert!(!copy::page_text(&p, true).contains("marker-card"));
    // Without Windows' list nobody knows which those are.
    assert!(!text(&first(unanswered)).contains("not used by TCP/IP"));
}

#[test]
fn no_adapter_and_no_answer_each_say_so() {
    let mut f = pc();
    f.adapters = Some(vec![]);
    f.interfaces = Some(vec![]);
    f.devices.clear();
    f.routes.clear();
    f.neighbours.clear();
    let p = first(f);
    assert_eq!(value(section(&p, "Adapters"), "Adapter"), "none found");
    let mut f = pc();
    f.adapters = None;
    f.devices.clear();
    let p = first(f);
    assert_eq!(
        value(section(&p, "Adapters"), "Adapter"),
        "Windows didn't list them"
    );

    for (got, why) in [
        (Got::Reading, summary::READING),
        (Got::Failed, summary::NOT_READ),
        (Got::TimedOut, summary::TIMED_OUT),
    ] {
        let p = page(got, None);
        assert_eq!(value(section(&p, "Adapters"), "Adapter"), why);
    }
}

#[test]
fn many_adapters_stay_in_one_folded_group() {
    let mut f = pc();
    for n in 0..200u32 {
        let a = Adapter {
            guid: format!("{{many-{n}}}"),
            luid: 0x1000 + u64::from(n),
            index4: 1000 + n,
            ..virtual_switch()
        };
        f.interfaces.as_mut().unwrap().push(iface(&a, false, 1));
        f.adapters.as_mut().unwrap().push(a);
    }
    let p = first(f);
    assert_eq!(
        section(&p, "more adapters").title,
        "203 more adapters (201 virtual, 1 disconnected, 1 disabled)"
    );
    assert_eq!(rows(section(&p, "more adapters"), "Adapter").len(), 203);
    assert!(p.sections.len() < 10);
}

/// The folding is remembered by the adapter, so another one coming or going moves nothing.
#[test]
fn every_section_has_a_key_of_its_own() {
    let p = first(pc());
    let mut keys: Vec<_> = p
        .sections
        .iter()
        .map(|s| s.key.clone().expect("a key"))
        .collect();
    keys.sort();
    let n = keys.len();
    keys.dedup();
    assert_eq!(keys.len(), n);
}

#[test]
fn routes_and_neighbours_are_tables() {
    let p = first(pc());
    let Item::Table(t) = &section(&p, "Routes, IPv4").items[0] else {
        panic!("no table")
    };
    assert_eq!(
        t.rows[0],
        ["0.0.0.0/0", "192.0.2.1", "Ethernet (12)", "25", "DHCP"]
    );
    assert_eq!(
        t.rows[1],
        [
            "192.0.2.0/24",
            "on this link",
            "Ethernet (12)",
            "281",
            "Windows"
        ]
    );
    // Sorted by value: a bigger metric, a higher address.
    assert!(t.sort_key(1, 3) > t.sort_key(0, 3));
    assert!(t.sort_key(1, 0) > t.sort_key(0, 0));
    let Item::Table(t) = &section(&p, "Routes, IPv6").items[0] else {
        panic!("no table")
    };
    assert_eq!(t.rows[1][0], "2001:db8::/64");
    let n = section(&p, "Neighbours");
    let Some(Item::Table(t)) = n.items.iter().find(|i| matches!(i, Item::Table(_))) else {
        panic!("no table")
    };
    assert_eq!(t.rows.len(), 2);
    assert_eq!(
        t.rows[0],
        [
            "192.0.2.1",
            "00-00-5E-00-53-77",
            "reachable, router",
            "Ethernet (12)"
        ]
    );
    assert!(t.missing(1, 1).is_some());
    assert_eq!(value(n, "Not listed"), "2 multicast and broadcast entries");
}

/// Everything identifying, as the unmasked page shows it.
const IDENTIFYING: &[&str] = &[
    "marker-host",
    "marker-primary.example",
    "marker-script.example",
    "marker-proxy.example",
    "marker-bypass.example",
    "marker-alias",
    "marker-switch",
    "marker-disabled",
    "marker-profile",
    "marker-suffix.example",
    "marker-search.example",
    "marker-class",
    "marker-ssid",
    "marker-vpn",
    "00-00-5E-00-53-01",
    "00-00-5E-00-53-02",
    "00-00-5E-00-53-03",
    "00-00-5E-00-53-04",
    "00-00-5E-00-53-77",
    "00-00-5E-00-53-88",
    "00-00-5E-00-53-99",
    "192.0.2.",
    "198.51.100.",
    "203.0.113.",
    "2001:db8:",
    "fd00:db8:",
    "fe80::1",
    "fe80::2",
    "100663390",
    "00-01-00-01-2A",
    ETH,
    WLAN,
    SWITCH,
    OFF,
    "0x0006000011110000",
];

#[test]
fn hiding_masks_every_identifying_value_and_nothing_else_needs_it() {
    let mut f = pc();
    // A dial-up or VPN connection: Windows names the adapter after it.
    f.adapters.as_mut().unwrap().push(Adapter {
        guid: "{vpn}".into(),
        luid: 0x17_0000_5555_0000,
        name: "marker-vpn".into(),
        description: "marker-vpn".into(),
        if_type: 23,
        oper: 1,
        index4: 50,
        gateways: vec![ip("203.0.113.200")],
        ..Adapter::default()
    });
    // A card that shows another address than the one built in.
    f.interfaces.as_mut().unwrap()[1].permanent_mac = vec![0, 0, 0x5E, 0, 0x53, 0x99];
    let p = first(f);
    let (shown, copied, drawn) = (
        copy::page_text(&p, false),
        copy::page_text(&p, true),
        copy::page_text(&copy::masked(&p), false),
    );
    for m in IDENTIFYING {
        assert!(shown.contains(m), "the page doesn't show {m}");
        assert!(!copied.contains(m), "a copy shows {m}:\n{copied}");
        assert!(!drawn.contains(m), "the masked page shows {m}");
    }
    // A name and a password in a proxy's address show nowhere.
    assert!(!shown.contains("secret") && !shown.contains("someone"));
    // What says nothing about whose PC it is stays.
    for keep in [
        "[hidden]/24, mask 255.255.255.0, from DHCP",
        "2 [hidden]",
        "0.0.0.0/0",
        "224.0.0.0/4",
        "VPN: a connection",
        "Example Gigabit Adapter",
        "Private, firewall on",
        "WPA3-Personal",
    ] {
        assert!(copied.contains(keep), "{keep:?} not in:\n{copied}");
    }
}

/// No label or heading ever holds an address: those are never masked.
#[test]
fn labels_and_headings_hold_nothing_identifying() {
    let p = first(pc());
    for (piece, t) in copy::pieces(&p) {
        if matches!(piece, copy::Piece::Heading(_) | copy::Piece::Label(..)) {
            for m in IDENTIFYING {
                assert!(!t.contains(m), "{t:?} holds {m}");
            }
        }
    }
}

/// Windows' numbers can be anything (a driver's bug, a newer Windows): no panic, and a page.
#[test]
fn random_answers_never_panic() {
    let mut rng = Rng(0x77);
    for _ in 0..300 {
        let mut n = || rng.next() as u32;
        let mut f = pc();
        f.build = n();
        for a in f.adapters.as_mut().unwrap() {
            a.flags = n();
            a.if_type = n() % 260;
            a.oper = n() as i32 % 9;
            (a.mtu, a.metric4, a.metric6, a.index6) = (n(), n(), n(), n());
            a.duid.truncate(n() as usize % 5);
            a.mac.truncate(n() as usize % 7);
            for x in &mut a.addresses {
                x.prefix = n() as u8;
                (x.prefix_origin, x.suffix_origin, x.dad) = (n() as i32, n() as i32, n() as i32);
                (x.valid, x.preferred) = (n(), n());
            }
        }
        for i in f.interfaces.as_mut().unwrap() {
            i.counters.in_bytes = u64::from(n()) << 32;
            i.receive_bps = u64::MAX - u64::from(n() % 2);
            (i.media, i.medium) = (n() as i32, n() as i32);
        }
        for r in &mut f.routes {
            (r.metric, r.prefix, r.origin) = (n(), n() as u8, n() as i32);
            r.protocol = n() as i32;
        }
        if let Ok(w) = &mut f.wifi {
            let c = w[0].connection.as_mut().unwrap();
            c.ssid = (0..n() % 40).map(|_| n() as u8).collect();
            (c.phy, c.auth, c.cipher) = (n() as i32, n() as i32, n() as i32);
            (c.quality, c.frequency_khz) = (n(), Some(n()));
        }
        let mut r = Reader::new(f);
        r.sample(Duration::ZERO);
        let s = r.sample(Duration::from_secs(1));
        assert!(!text(&page(Got::Read(&s), None)).is_empty());
    }
}
