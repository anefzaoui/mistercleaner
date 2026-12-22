//! The Network category: this PC's names and proxies, every adapter with its addresses, DHCP,
//! DNS, Wi-Fi and driver, the routing tables and the neighbours. Everything `ipconfig /all`
//! shows, and more. Only reads, and no network request of its own: no public address lookup, no
//! name query, no ping, no Wi-Fi scan. Wi-Fi profiles and their passwords are never opened.
//!
//! # Every field, its source and the first Windows that gives it
//!
//! | Field | Source | Windows |
//! |---|---|---|
//! | Host name, primary DNS suffix | `GetComputerNameExW` | 7 |
//! | DNS suffix search list | the DNS client's policy, else `Tcpip\Parameters` (`SearchList`), else the suffixes in use | 7 |
//! | Node type, IP routing, WINS proxy | `GetNetworkParams` | 7 |
//! | Proxy for services | `WinHttpGetDefaultProxyConfiguration` (reads the settings) | 7 |
//! | Your proxy, its script, automatic detection | `WinHttpGetIEProxyConfigForCurrentUser` (reads the settings) | 7 |
//! | Name, description, type, MAC address, MTU, index, metric, LUID, GUID | `GetAdaptersAddresses` | 7 |
//! | State, media state, link speed, built-in MAC address | `GetIfTable2` | 7 |
//! | Bytes, packets, errors, discards; the rates and the last minute | `GetIfTable2`, each second | 7 |
//! | IPv4 and IPv6 addresses: prefix, origin, state, lifetimes | `GetAdaptersAddresses` | 7 |
//! | Gateways, DNS and WINS servers, suffixes | `GetAdaptersAddresses` | 7 |
//! | DHCP on or off, its server; DHCPv6 server, IAID, DUID | `GetAdaptersAddresses` | 7 |
//! | DHCP lease from and until, class ID, automatic addresses | `Tcpip\Parameters\Interfaces\{GUID}` | 7 |
//! | DNS registration, NetBIOS over TCP/IP | `GetAdaptersAddresses`, `NetBT\Parameters\Interfaces` | 7 |
//! | Network name, Public, Private or Domain | the Network List Manager (COM) | 7 |
//! | The firewall on that kind of network | its policy, else its settings | 7 |
//! | Wi-Fi signal, channel | `WlanQueryInterface` | 7 (signal in dBm: when the driver tells) |
//! | Wi-Fi band, standard, rates | `WlanQueryInterface` (the connection), `WlanGetNetworkBssList`; from 11 24H2 on `WlanQueryInterface` (the connection's quality), which needs no permission | 7 |
//! | Each link of a Wi-Fi 7 connection over several | `WlanQueryInterface` (the connection's quality) | 11 24H2 |
//! | Wi-Fi network, access point, security | `WlanQueryInterface` (the connection) | 7 to 11 23H2; from 11 24H2 on only with permission to read the PC's location, which Mister Cleaner doesn't ask for |
//! | Driver, version, date, provider, maker, problem code | SetupAPI's device properties | 7 |
//! | Routes | `GetIpForwardTable2` | 7 |
//! | Neighbours (ARP and NDP) | `GetIpNetTable2` | 7 |

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::time::Duration;

use crate::cpu::RegValue;
use crate::os::Stamp;
use crate::os_more::Firewall;

/// The first build (an Insider one, before 24H2) whose Wi-Fi calls that name the network or the
/// access point ask the user for the PC's location, and show it in use while they are made.
pub const WIFI_ASKS_LOCATION: u32 = 25977;

/// What the Network page asks Windows. Every method only reads, and none makes a request on the
/// network.
pub trait NetSystem {
    fn build(&self) -> u32;
    /// Seconds since 1970 (UTC).
    fn now(&self) -> i64;
    /// A time in this PC's own time zone.
    fn local(&self, unix: i64) -> Option<Stamp>;
    fn host_name(&self) -> Option<String>;
    fn primary_suffix(&self) -> Option<String>;
    fn params(&self) -> Option<Params>;
    fn adapters(&self) -> Option<Vec<Adapter>>;
    fn interfaces(&self) -> Option<Vec<Interface>>;
    fn routes(&self) -> Option<Vec<Route>>;
    fn neighbours(&self) -> Option<Vec<Neighbour>>;
    /// Each Wi-Fi interface's connection. `ask` false: only what needs no permission to read
    /// the PC's location. `Err` says why there is none.
    fn wifi(&mut self, ask: bool) -> Result<Vec<Wifi>, WifiError>;
    fn profiles(&self) -> Option<Vec<Profile>>;
    fn devices(&self) -> Option<Vec<NetDevice>>;
    fn service_proxy(&self) -> Option<Proxy>;
    fn user_proxy(&self) -> Option<Proxy>;
    /// Each firewall profile, in the order of [`crate::os_more::PROFILES`].
    fn firewall(&self) -> Vec<Firewall>;
    /// Whether the firewall's service runs.
    fn firewall_service(&self) -> Option<bool>;
    /// A value under HKEY_LOCAL_MACHINE.
    fn reg(&self, key: &str, value: &str) -> Option<RegValue>;
}

/// `GetNetworkParams`' settings of the whole PC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Params {
    pub node_type: u32,
    pub routing: bool,
    pub wins_proxy: bool,
}

/// One of an adapter's addresses, with Windows' numbers for where it came from and its state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub ip: IpAddr,
    pub prefix: u8,
    /// `NL_PREFIX_ORIGIN`, `NL_SUFFIX_ORIGIN`, `NL_DAD_STATE`.
    pub prefix_origin: i32,
    pub suffix_origin: i32,
    pub dad: i32,
    /// Seconds left ([`u32::MAX`]: no limit).
    pub valid: u32,
    pub preferred: u32,
}

/// An adapter as `GetAdaptersAddresses` gives it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Adapter {
    /// "{4D36E972-...}".
    pub guid: String,
    pub luid: u64,
    /// Windows' name for the connection ("Ethernet"), which people can change.
    pub name: String,
    pub description: String,
    pub mac: Vec<u8>,
    pub flags: u32,
    /// `IFTYPE` and `IF_OPER_STATUS`.
    pub if_type: u32,
    pub oper: i32,
    pub mtu: u32,
    pub index4: u32,
    pub index6: u32,
    pub metric4: u32,
    pub metric6: u32,
    pub addresses: Vec<Address>,
    pub gateways: Vec<IpAddr>,
    pub dns: Vec<IpAddr>,
    pub wins: Vec<IpAddr>,
    pub suffix: String,
    pub suffixes: Vec<String>,
    pub dhcp4: Option<IpAddr>,
    pub dhcp6: Option<IpAddr>,
    pub duid: Vec<u8>,
    pub iaid: u32,
}

/// `IP_ADAPTER_*` flags.
pub const DDNS: u32 = 0x1;
pub const REGISTER_SUFFIX: u32 = 0x2;
pub const DHCP4: u32 = 0x4;
pub const NETBIOS: u32 = 0x40;
pub const IPV4: u32 = 0x80;
pub const IPV6: u32 = 0x100;

/// An interface as `GetIfTable2` gives it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Interface {
    pub luid: u64,
    pub index: u32,
    /// It is a real device, not one a program or Windows makes.
    pub hardware: bool,
    /// `NDIS_PHYSICAL_MEDIUM`, `NET_IF_MEDIA_CONNECT_STATE`.
    pub medium: i32,
    pub media: i32,
    pub permanent_mac: Vec<u8>,
    /// Bits per second (0 or [`u64::MAX`]: not known).
    pub receive_bps: u64,
    pub send_bps: u64,
    pub counters: Counters,
}

/// What an interface moved since it started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub in_bytes: u64,
    pub out_bytes: u64,
    pub in_packets: u64,
    pub out_packets: u64,
    pub in_errors: u64,
    pub out_errors: u64,
    pub in_discards: u64,
    pub out_discards: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub destination: IpAddr,
    pub prefix: u8,
    pub gateway: IpAddr,
    pub index: u32,
    pub metric: u32,
    /// `NL_ROUTE_ORIGIN`.
    pub origin: i32,
    /// `NL_ROUTE_PROTOCOL`.
    pub protocol: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Neighbour {
    pub ip: IpAddr,
    pub mac: Vec<u8>,
    pub index: u32,
    /// `NL_NEIGHBOR_STATE`.
    pub state: i32,
    pub router: bool,
}

/// A Wi-Fi interface's connection now, with Windows' numbers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wifi {
    pub guid: String,
    /// `WLAN_INTERFACE_STATE` (1: connected).
    pub state: i32,
    pub channel: Option<u32>,
    pub rssi: Option<i32>,
    pub connection: Option<WifiConnection>,
    /// How good the connection is, asked for where `connection` can't be.
    pub quality: Option<Quality>,
}

/// A Wi-Fi connection's quality (`WLAN_REALTIME_CONNECTION_QUALITY`): nothing that tells where
/// the PC is, so Windows gives it without the permission to read the PC's location.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quality {
    pub phy: i32,
    /// Signal quality, 0 to 100.
    pub percent: u32,
    /// Kilobits per second.
    pub receive_kbps: u32,
    pub send_kbps: u32,
    /// One, or with Wi-Fi 7 several at once.
    pub links: Vec<Link>,
}

/// One of a Wi-Fi connection's radio links.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub khz: u32,
    pub dbm: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WifiConnection {
    pub ssid: Vec<u8>,
    pub bssid: [u8; 6],
    pub phy: i32,
    /// Signal quality, 0 to 100.
    pub quality: u32,
    /// Kilobits per second.
    pub receive_kbps: u32,
    pub send_kbps: u32,
    pub secured: bool,
    pub auth: i32,
    pub cipher: i32,
    /// The access point's centre frequency, in kHz.
    pub frequency_khz: Option<u32>,
}

/// Why there are no Wi-Fi details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WifiError {
    /// Windows' Wi-Fi service doesn't run.
    Stopped,
    /// Windows has no Wi-Fi support installed (some Server editions).
    Missing,
    Failed(u32),
}

/// A connected network as Windows' network list has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    /// The adapter's GUID.
    pub guid: String,
    pub name: String,
    /// `NLM_NETWORK_CATEGORY`: 0 public, 1 private, 2 domain.
    pub category: i32,
    /// `NLM_CONNECTIVITY`.
    pub connectivity: i32,
}

/// A network adapter as Device Manager knows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetDevice {
    pub guid: String,
    pub instance: String,
    /// The device ("Intel(R) Ethernet Controller I225-V") and its connection ("Ethernet").
    pub name: String,
    pub connection: Option<String>,
    pub service: Option<String>,
    pub version: Option<String>,
    /// A FILETIME.
    pub date: Option<u64>,
    pub provider: Option<String>,
    pub maker: Option<String>,
    pub inf: Option<String>,
    /// Device Manager's problem code (22: disabled).
    pub problem: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Proxy {
    pub detect: bool,
    pub script: Option<String>,
    pub server: Option<String>,
    pub bypass: Option<String>,
}

/// What the registry says about an adapter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdapterReg {
    pub lease_from: Option<i64>,
    pub lease_until: Option<i64>,
    pub lease_from_text: Option<Stamp>,
    pub lease_until_text: Option<Stamp>,
    pub class_id: Option<String>,
    pub autoconfiguration: bool,
    /// 0: as DHCP says, 1: on, 2: off.
    pub netbios: Option<u32>,
}

/// What changes seldom: read again when an adapter or an address changes, else every
/// [`SLOW_EVERY`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slow {
    pub host_name: Option<String>,
    pub primary_suffix: Option<String>,
    /// The search list as set, by a policy or by hand (empty: Windows makes its own).
    pub search_list: Vec<String>,
    pub params: Option<Params>,
    pub service_proxy: Option<Proxy>,
    pub user_proxy: Option<Proxy>,
    pub profiles: Option<Vec<Profile>>,
    pub devices: Option<Vec<NetDevice>>,
    pub firewall: Vec<Firewall>,
    pub firewall_service: Option<bool>,
    /// By the adapter's GUID.
    pub reg: HashMap<String, AdapterReg>,
}

/// An interface's rates, in bytes per second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rates {
    pub receive: f64,
    pub send: f64,
    /// The last minute's, oldest first.
    pub received: Vec<f64>,
    pub sent: Vec<f64>,
}

/// The whole page's facts at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub build: u32,
    pub at: i64,
    pub adapters: Option<Vec<Adapter>>,
    pub interfaces: Option<Vec<Interface>>,
    pub routes: Option<Vec<Route>>,
    pub neighbours: Option<Vec<Neighbour>>,
    pub wifi: Result<Vec<Wifi>, WifiError>,
    pub slow: Arc<Slow>,
    /// By LUID; none until two samples were taken.
    pub rates: HashMap<u64, Rates>,
}

pub const SLOW_EVERY: Duration = Duration::from_secs(30);
/// How many samples the last minute's graph keeps.
pub const HISTORY: usize = 60;
/// Samples further apart than this start the graph anew.
const GAP: Duration = Duration::from_secs(5);

/// The kinds of adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ethernet,
    Wifi,
    Bluetooth,
    Mobile,
    Vpn,
    Virtual,
    Tunnel,
    Loopback,
    Other,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Ethernet => "Ethernet",
            Kind::Wifi => "Wi-Fi",
            Kind::Bluetooth => "Bluetooth",
            Kind::Mobile => "Mobile broadband",
            Kind::Vpn => "VPN",
            Kind::Virtual => "Virtual",
            Kind::Tunnel => "Tunnel",
            Kind::Loopback => "Loopback",
            Kind::Other => "Other",
        }
    }

    /// A device people plug in or have built in, not one a program or Windows makes.
    pub fn is_real(self) -> bool {
        matches!(
            self,
            Kind::Ethernet | Kind::Wifi | Kind::Bluetooth | Kind::Mobile | Kind::Other
        )
    }
}

/// Whether a device's place in the tree says software made it: it is no card.
pub fn made_by_software(instance: &str) -> bool {
    let id = instance.to_ascii_uppercase();
    id.starts_with(r"ROOT\") || id.starts_with(r"SWD\")
}

/// An adapter's kind, from its type (`IFTYPE`), whether it is hardware, its physical medium and
/// where its device is attached.
pub fn kind(a: &Adapter, i: Option<&Interface>, d: Option<&NetDevice>) -> Kind {
    let described = a.description.to_ascii_lowercase();
    let vpn = [
        "wireguard",
        "wintun",
        "tap-windows",
        "openvpn",
        "tailscale",
        "vpn",
    ]
    .iter()
    .any(|w| described.contains(w));
    // Made by software: by its driver's word, or by its device's place in the tree.
    let made = i.is_some_and(|i| !i.hardware) || d.is_some_and(|d| made_by_software(&d.instance));
    match a.if_type {
        24 => Kind::Loopback,
        131 => Kind::Tunnel,
        23 => Kind::Vpn,
        _ if made && vpn => Kind::Vpn,
        53 if vpn => Kind::Vpn,
        _ if i.is_some_and(|i| i.medium == 10) => Kind::Bluetooth,
        _ if made => Kind::Virtual,
        71 => Kind::Wifi,
        243 | 244 => Kind::Mobile,
        6 => Kind::Ethernet,
        53 => Kind::Virtual,
        _ => Kind::Other,
    }
}

/// Reads `WLAN_REALTIME_CONNECTION_QUALITY` (wlanapi.h): six numbers, then the links, each its
/// number, frequency, width, signal and set of rates.
pub fn quality(b: &[u8]) -> Option<Quality> {
    const HEAD: usize = 24;
    // 4 + 4 + 4 + 4, then a length and 126 rates of two bytes.
    const LINK: usize = 272;
    let number = |at: usize| {
        let four = b.get(at..at + 4)?;
        Some(u32::from_le_bytes(four.try_into().ok()?))
    };
    let count = number(HEAD - 4)? as usize;
    let links = b[HEAD..]
        .as_chunks::<LINK>()
        .0
        .iter()
        .take(count)
        .filter_map(|l| {
            let number = |at: usize| Some(u32::from_le_bytes(l.get(at..at + 4)?.try_into().ok()?));
            // Named for MHz, documented in kHz: no channel is at 100 GHz, or below 100 MHz.
            let f = number(4)?;
            Some(Link {
                khz: if f < 100_000 { f * 1000 } else { f },
                dbm: number(12)? as i32,
            })
        });
    Some(Quality {
        phy: number(0)? as i32,
        percent: number(4)?,
        receive_kbps: number(8)?,
        send_kbps: number(12)?,
        links: links.collect(),
    })
}

/// Who made a route. Windows calls its own routes "manual" by origin, as it does those set by
/// hand and most of DHCP's: only the protocol tells its own from the others.
pub fn route_from(origin: i32, protocol: i32) -> &'static str {
    match (origin, protocol) {
        (2, _) => "DHCP",
        (3, _) => "the router",
        (4, _) => "6to4",
        // MIB_IPPROTO_LOCAL.
        (1, _) | (0, 2) => "Windows",
        // MIB_IPPROTO_NETMGMT, and the static routes of Windows' routing service.
        (0, 3 | 10006 | 10007) => "DHCP or by hand",
        (0, 4..=16) => "a routing protocol",
        _ => "unknown",
    }
}

/// An IPv4 prefix length as a subnet mask.
pub fn subnet_mask(prefix: u8) -> Ipv4Addr {
    let host = 32 - u32::from(prefix.min(32));
    Ipv4Addr::from(u32::MAX.checked_shl(host).unwrap_or(0))
}

/// What an IPv6 address is for, from its prefix; a global one made up at random is temporary.
pub fn v6_kind(a: &Address) -> &'static str {
    const RANDOM: i32 = 5;
    let IpAddr::V6(ip) = a.ip else {
        return "";
    };
    let s = ip.segments();
    match s {
        _ if ip.is_loopback() => "loopback",
        [0xFE80..=0xFEBF, ..] => "link-local",
        [0xFEC0..=0xFEFF, ..] => "site-local",
        [0xFC00..=0xFDFF, ..] => "unique local",
        [0x2002, ..] => "6to4",
        [0x2001, 0, ..] => "Teredo",
        _ if a.suffix_origin == RANDOM => "temporary",
        _ => "global",
    }
}

/// How this PC finds others by NetBIOS name, as `ipconfig` names it.
pub fn node_type(n: u32) -> Option<&'static str> {
    Some(match n {
        1 => "Broadcast",
        2 => "Peer-to-peer",
        4 => "Mixed",
        8 => "Hybrid",
        _ => return None,
    })
}

/// "00-00-5E-00-53-01"; none for no address, or all zeros.
pub fn mac(m: &[u8]) -> Option<String> {
    m.iter().any(|&b| b != 0).then(|| dashed(m))
}

/// Bytes as Windows writes identifiers: "00-01-2A".
pub fn dashed(b: &[u8]) -> String {
    let parts: Vec<String> = b.iter().map(|b| format!("{b:02X}")).collect();
    parts.join("-")
}

/// What a DHCP unique identifier (RFC 8415) was made from.
pub fn duid_kind(d: &[u8]) -> Option<&'static str> {
    Some(match d {
        [0, 1, ..] => "hardware address and time",
        [0, 2, ..] => "maker's number",
        [0, 3, ..] => "hardware address",
        [0, 4, ..] => "UUID",
        _ => return None,
    })
}

/// What stands between the servers of a proxy list: WinHTTP documents semicolons and whitespace,
/// and commas are seen in lists written by hand.
pub fn separates(c: char) -> bool {
    c.is_whitespace() || c == ';' || c == ','
}

/// Proxy servers or a script's address without a name and password: `me:pw@host` reads `host`,
/// in each of the servers a setting lists (`http=... https=...`). A password can hold a
/// separator too, so what may be a piece of one reads `[hidden]`: too much is hidden rather
/// than a password shown.
pub fn without_sign_in(s: &str) -> String {
    const HIDDEN: &str = "[hidden]";
    // Where the server starts: past "http=" (the scheme it serves) and "http://". None: it has
    // no scheme.
    let start = |part: &str| match part.find("://") {
        Some(i) => Some(i + 3),
        None => part
            .split_once('=')
            .map(|(scheme, _)| scheme)
            .filter(|scheme| {
                ["http", "https", "ftp", "socks"]
                    .iter()
                    .any(|known| scheme.eq_ignore_ascii_case(known))
            })
            .map(|scheme| scheme.len() + 1),
    };
    let port = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    let one = |part: &str| {
        let (head, rest) = part.split_at(start(part).unwrap_or(0));
        // The sign-in ends at the last '@' before the path. One in the path itself is not a
        // sign-in, unless what stands before the '/' can't be a server and its port: then a
        // password holds the '/'.
        let end = |t: &str| t.find(['/', '?', '#']).unwrap_or(t.len());
        let server = |t: &str| match t.rsplit_once(':') {
            Some((h, p)) => t.ends_with(']') || (!h.is_empty() && !p.is_empty() && port(p)),
            None => true,
        };
        let cut = end(rest);
        let at = match rest[..cut].rfind('@') {
            Some(at) => Some(at),
            None if cut < rest.len() && !server(&rest[..cut]) => rest.rfind('@'),
            None => None,
        };
        let shown = at.map_or(rest, |at| &rest[at + 1..]);
        // "me:pw" with no server after it: a sign-in cut short by a separator in it.
        let host = &shown[..end(shown)];
        match host.rsplit_once(':') {
            Some((_, p)) if !host.ends_with(']') && !port(p) => HIDDEN.to_string(),
            _ => format!("{head}{shown}"),
        }
    };
    let parts: Vec<&str> = s.split(separates).collect();
    let mut shown: Vec<String> = parts.iter().map(|p| one(p)).collect();
    for (k, part) in parts.iter().enumerate() {
        // An '@' with no scheme before it: the sign-in may have begun in the parts before, back
        // to the last one with a scheme.
        if !part.contains('@') || start(part).is_some() {
            continue;
        }
        for j in (0..k).rev() {
            if !parts[j].is_empty() {
                shown[j] = HIDDEN.to_string();
            }
            if start(parts[j]).is_some() {
                break;
            }
        }
    }
    let mut out = String::new();
    let mut between = s.chars().filter(|&c| separates(c));
    for part in shown {
        out.push_str(&part);
        out.extend(between.next());
    }
    out
}

/// A Wi-Fi band, from a channel's centre frequency in kHz.
pub fn band(khz: u32) -> Option<&'static str> {
    Some(match khz / 1000 {
        2400..=2500 => "2.4 GHz",
        4900..=5924 => "5 GHz",
        5925..=7125 => "6 GHz",
        57_000..=71_000 => "60 GHz",
        _ => return None,
    })
}

/// A Wi-Fi channel's number, from its centre frequency in kHz.
pub fn channel(khz: u32) -> Option<u32> {
    let mhz = khz / 1000;
    Some(match mhz {
        2484 => 14,
        2412..=2472 => (mhz - 2407) / 5,
        5000..=5924 => (mhz - 5000) / 5,
        5955..=7125 => (mhz - 5950) / 5,
        _ => return None,
    })
}

/// A Wi-Fi standard (`DOT11_PHY_TYPE`).
pub fn phy(n: i32) -> Option<&'static str> {
    Some(match n {
        2 | 5 => "802.11b",
        4 => "802.11a",
        6 => "802.11g",
        7 => "Wi-Fi 4 (802.11n)",
        8 => "Wi-Fi 5 (802.11ac)",
        9 => "WiGig (802.11ad)",
        10 => "Wi-Fi 6 (802.11ax)",
        11 => "Wi-Fi 7 (802.11be)",
        _ => return None,
    })
}

/// How a Wi-Fi network lets devices in (`DOT11_AUTH_ALGORITHM`).
pub fn security(c: &WifiConnection) -> String {
    if !c.secured {
        return "open (no password, nothing encrypted)".into();
    }
    match c.auth {
        1 => "WEP or open",
        2 => "WEP (shared key)",
        3 => "WPA-Enterprise",
        4 => "WPA-Personal",
        6 => "WPA2-Enterprise",
        7 => "WPA2-Personal",
        8 => "WPA3-Enterprise 192-bit",
        9 => "WPA3-Personal",
        10 => "Enhanced Open (OWE)",
        11 => "WPA3-Enterprise",
        n => return format!("unknown ({n})"),
    }
    .into()
}

/// A Wi-Fi network's encryption (`DOT11_CIPHER_ALGORITHM`).
pub fn cipher(n: i32) -> Option<&'static str> {
    Some(match n {
        1 | 5 | 257 => "WEP",
        2 => "TKIP",
        4 => "AES (CCMP)",
        8 => "AES (GCMP)",
        9 => "AES-256 (GCMP)",
        10 => "AES-256 (CCMP)",
        _ => return None,
    })
}

/// A Wi-Fi network's name: bytes, which are nearly always UTF-8. None for a hidden one.
pub fn ssid(b: &[u8]) -> Option<String> {
    let s: String = String::from_utf8_lossy(b)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    (!s.trim().is_empty()).then_some(s)
}

/// Whether a range of addresses is the same on every PC (every address, this PC itself, all
/// multicast, link-local as a whole), so it says nothing about this one.
pub fn everyones(ip: IpAddr, prefix: u8) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            (v4.is_unspecified() && prefix == 0)
                || (v4.is_loopback() && prefix >= 8)
                || (v4 == Ipv4Addr::new(224, 0, 0, 0) && prefix == 4)
                || v4.is_broadcast()
        }
        IpAddr::V6(v6) => {
            (v6.is_unspecified() && prefix == 0)
                || v6.is_loopback()
                || (v6 == Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 0) && prefix <= 64)
                || (v6 == Ipv6Addr::new(0xFF00, 0, 0, 0, 0, 0, 0, 0) && prefix == 8)
        }
    }
}

/// A DNS suffix search list as the registry keeps it: separated by commas (or `;`, spaces).
pub fn search_list(s: &str) -> Vec<String> {
    s.split([',', ';', ' '])
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

fn text(v: Option<RegValue>) -> Option<String> {
    match v {
        Some(RegValue::Str(s)) if !s.trim().is_empty() => Some(s),
        _ => None,
    }
}

fn number(v: Option<RegValue>) -> Option<u32> {
    match v {
        Some(RegValue::Dword(d)) => Some(d),
        _ => None,
    }
}

fn read_reg(sys: &impl NetSystem, guid: &str) -> AdapterReg {
    let tcpip = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters";
    let own = format!(r"{tcpip}\Interfaces\{guid}");
    let time = |v| number(sys.reg(&own, v)).map(i64::from).filter(|&t| t > 0);
    let (from, until) = (time("LeaseObtainedTime"), time("LeaseTerminatesTime"));
    let auto = |key: &str| number(sys.reg(key, "IPAutoconfigurationEnabled"));
    AdapterReg {
        lease_from: from,
        lease_until: until,
        lease_from_text: from.and_then(|t| sys.local(t)),
        lease_until_text: until.and_then(|t| sys.local(t)),
        class_id: text(sys.reg(&own, "DhcpClassId")),
        // On unless turned off, for the adapter or for all of them.
        autoconfiguration: auto(&own).or_else(|| auto(tcpip)) != Some(0),
        netbios: number(sys.reg(
            &format!(r"SYSTEM\CurrentControlSet\Services\NetBT\Parameters\Interfaces\Tcpip_{guid}"),
            "NetbiosOptions",
        )),
    }
}

fn read_slow(sys: &impl NetSystem, adapters: &[Adapter]) -> Slow {
    let list = |key: &str| text(sys.reg(key, "SearchList")).map(|s| search_list(&s));
    Slow {
        host_name: sys.host_name(),
        primary_suffix: sys.primary_suffix(),
        search_list: list(r"SOFTWARE\Policies\Microsoft\Windows NT\DNSClient")
            .or_else(|| list(r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters"))
            .unwrap_or_default(),
        params: sys.params(),
        service_proxy: sys.service_proxy(),
        user_proxy: sys.user_proxy(),
        profiles: sys.profiles(),
        devices: sys.devices(),
        firewall: sys.firewall(),
        firewall_service: sys.firewall_service(),
        reg: adapters
            .iter()
            .map(|a| (a.guid.clone(), read_reg(sys, &a.guid)))
            .collect(),
    }
}

/// A number that changes when an adapter comes, goes, connects or changes its addresses: the
/// slow facts are then read again. An address' lifetimes, which count down, are left out.
fn stamp(adapters: &[Adapter]) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    for a in adapters {
        (&a.guid, a.oper, &a.gateways, &a.dns, a.dhcp4).hash(&mut h);
        for x in &a.addresses {
            (x.ip, x.dad).hash(&mut h);
        }
    }
    h.finish()
}

/// The rates measured so far, by an interface's LUID.
type History = HashMap<u64, VecDeque<(f64, f64)>>;

/// Reads the page's facts again and again, keeping what tells the rates and the last minute.
pub struct Reader<S> {
    pub sys: S,
    /// The slow facts, the adapters' stamp they were read for, and when.
    slow: Option<(Arc<Slow>, u64, Duration)>,
    last: Option<(Duration, HashMap<u64, Counters>)>,
    history: History,
}

impl<S: NetSystem> Reader<S> {
    pub fn new(sys: S) -> Self {
        Reader {
            sys,
            slow: None,
            last: None,
            history: HashMap::new(),
        }
    }

    /// Everything now; `at` is the time on any clock that only goes forward.
    pub fn sample(&mut self, at: Duration) -> Snapshot {
        let build = self.sys.build();
        let adapters = self.sys.adapters();
        let interfaces = self.sys.interfaces();
        let list = adapters.as_deref().unwrap_or_default();
        let now = stamp(list);
        let slow = match &self.slow {
            Some((s, of, read)) if *of == now && at.saturating_sub(*read) < SLOW_EVERY => s.clone(),
            _ => {
                let s = Arc::new(read_slow(&self.sys, list));
                self.slow = Some((s.clone(), now, at));
                s
            }
        };
        self.measure(at, interfaces.as_deref().unwrap_or_default());
        Snapshot {
            build,
            at: self.sys.now(),
            routes: self.sys.routes(),
            neighbours: self.sys.neighbours(),
            // Asked only when there is a Wi-Fi adapter.
            wifi: if list.iter().any(|a| a.if_type == 71) {
                self.sys.wifi(build < WIFI_ASKS_LOCATION)
            } else {
                Ok(Vec::new())
            },
            slow,
            rates: self
                .history
                .iter()
                .filter_map(|(luid, h)| {
                    let &(receive, send) = h.back()?;
                    Some((
                        *luid,
                        Rates {
                            receive,
                            send,
                            received: h.iter().map(|r| r.0).collect(),
                            sent: h.iter().map(|r| r.1).collect(),
                        },
                    ))
                })
                .collect(),
            adapters,
            interfaces,
        }
    }

    /// Adds each interface's rates since the last sample to its history.
    fn measure(&mut self, at: Duration, interfaces: &[Interface]) {
        let counters: HashMap<u64, Counters> =
            interfaces.iter().map(|i| (i.luid, i.counters)).collect();
        let last = self.last.take();
        let gone = |(then, _): &(Duration, _)| at.saturating_sub(*then);
        match last.filter(|l| gone(l) <= GAP) {
            Some((then, before)) => {
                let secs = at.saturating_sub(then).as_secs_f64();
                self.history.retain(|luid, _| counters.contains_key(luid));
                for (luid, c) in &counters {
                    let Some(b) = before.get(luid).filter(|_| secs > 0.0) else {
                        continue;
                    };
                    // A driver that restarted counts from nothing again.
                    let rate = |now: u64, then: u64| now.saturating_sub(then) as f64 / secs;
                    let h = self.history.entry(*luid).or_default();
                    h.push_back((rate(c.in_bytes, b.in_bytes), rate(c.out_bytes, b.out_bytes)));
                    while h.len() > HISTORY {
                        h.pop_front();
                    }
                }
            }
            None => self.history.clear(),
        }
        self.last = Some((at, counters));
    }
}
