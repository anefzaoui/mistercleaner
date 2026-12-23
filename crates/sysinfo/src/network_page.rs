//! The Network page, built from a [`Snapshot`]: this PC's names, the adapters in use each in a
//! card of its own, the others folded under a count, the proxies, the routes and the neighbours.
//!
//! Every address, name and identifier is marked private, so the "hide identifying details"
//! switch masks it. Labels and headings are never masked: an adapter's card is headed by its
//! kind and device, never by the connection's name, which people choose.

use std::net::IpAddr;

use crate::fmt;
use crate::live::{self, Live};
use crate::model::*;
use crate::network::*;
use crate::os_more::PROFILES;
use crate::summary::{self, Got};

/// The most rows a table shows; how many more there are is said under it.
const MAX_ROWS: usize = 512;

const NOT_TOLD: &str = "Windows doesn't say";
const NOT_LISTED: &str = "Windows didn't list them";

pub fn page(facts: Got<'_, Snapshot>, now: Option<&Live>) -> Page {
    // The live sample is newer than the first read.
    let snapshot = now.and_then(|l| l.network.as_deref()).or(facts.get());
    let failed = now.is_some_and(|l| l.failed);
    let mut p = Page {
        id: "network".into(),
        title: "Network".into(),
        note: None,
        sections: Vec::new(),
    };
    let Some(s) = snapshot else {
        p.sections.push(
            Section::new("Adapters")
                .key("adapters")
                .row(Row::missing("Adapter", facts.why())),
        );
        return p;
    };
    let mut adapters: Vec<Card> = s
        .adapters
        .iter()
        .flatten()
        .map(|a| Card::new(s, a, failed))
        .collect();
    adapters.sort_by_key(|c| (c.order(), c.metric(), c.a.index4.max(c.a.index6)));
    let (open, folded): (Vec<_>, Vec<_>) = adapters.into_iter().partition(Card::in_use);
    let unlisted = unlisted_devices(s);

    p.sections.push(this_pc(s, &open));
    for c in &open {
        p.sections.push(c.section());
    }
    if open.is_empty() && folded.is_empty() && unlisted.is_empty() {
        let why = match s.adapters {
            Some(_) => "none found",
            None => NOT_LISTED,
        };
        p.sections.push(
            Section::new("Adapters")
                .key("adapters")
                .row(Row::missing("Adapter", why)),
        );
    }
    if !folded.is_empty() || !unlisted.is_empty() {
        p.sections.push(others(&folded, &unlisted));
    }
    p.sections.push(proxies(s));
    p.sections.push(routes(s, false));
    p.sections.push(routes(s, true));
    p.sections.push(neighbours(s));
    p
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// "[hidden]", or how many are: "3 [hidden]".
fn hidden(n: usize) -> String {
    match n {
        1 => crate::copy::HIDDEN.to_string(),
        n => format!("{n} {}", crate::copy::HIDDEN),
    }
}

/// A private row of one or more values.
fn private_list(label: &str, v: &[String]) -> Row {
    Row::new(label, v.join(", ")).private_as(hidden(v.len()))
}

/// Hidden with the identifying details, unless it says why there is no value.
fn private(r: Row) -> Row {
    if r.missing { r } else { r.private() }
}

fn or_why(label: &str, v: Option<&String>, why: &str) -> Row {
    match v.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(s) => Row::new(label, s),
        None => Row::missing(label, why),
    }
}

// ---- This PC ----

fn this_pc(s: &Snapshot, open: &[Card]) -> Section {
    let f = &s.slow;
    let mut sec = Section::new("This PC")
        .key("pc")
        .row(
            private(or_why("Host name", f.host_name.as_ref(), NOT_TOLD))
                .hint("The name other devices on the network know this PC by."),
        )
        .row(
            private(or_why(
                "Primary DNS suffix",
                f.primary_suffix.as_ref(),
                "none: this PC is in no domain",
            ))
            .hint("Added to this PC's name to make its full name, usually a company's domain."),
        );
    let (list, made) = if f.search_list.is_empty() {
        // As Windows does without a list: the primary suffix, then the connections' own.
        let own = open.iter().map(|c| &c.a.suffix).filter(|x| !x.is_empty());
        let mut l: Vec<String> = f.primary_suffix.iter().chain(own).cloned().collect();
        let mut seen = std::collections::HashSet::new();
        l.retain(|x| seen.insert(x.to_lowercase()));
        (l, true)
    } else {
        (f.search_list.clone(), false)
    };
    sec = sec.row(
        if list.is_empty() {
            Row::missing("DNS suffix search list", "empty: no suffix is set")
        } else {
            private_list("DNS suffix search list", &list)
        }
        .hint(if made {
            "The endings Windows tries when a name has no dot. None is set, so Windows uses this PC's own suffix and its connections'."
        } else {
            "The endings Windows tries when a name has no dot, as set on this PC or by a policy."
        }),
    );
    let flag = |label: &str, v: Option<bool>| match v {
        Some(on) => Row::new(label, if on { "on" } else { "off" }),
        None => Row::missing(label, NOT_TOLD),
    };
    sec.row(
        match f.params.map(|p| (node_type(p.node_type), p.node_type)) {
            Some((Some(n), _)) => Row::new("Node type", n),
            Some((None, n)) => Row::missing("Node type", format!("unknown ({n})")),
            None => Row::missing("Node type", NOT_TOLD),
        }
        .hint("How Windows looks up old-style NetBIOS names: by asking everyone (broadcast), a WINS server (peer-to-peer), or both (mixed, hybrid)."),
    )
    .row(
        flag("IP routing", f.params.map(|p| p.routing))
            .hint("Whether this PC passes traffic on between its networks, as a router does."),
    )
    .row(
        flag("WINS proxy", f.params.map(|p| p.wins_proxy))
            .hint("Whether this PC answers old-style name questions for others."),
    )
}

// ---- Proxies ----

fn proxies(s: &Snapshot) -> Section {
    let hosts = |v: &str| v.split(separates).filter(|x| !x.is_empty()).count().max(1);
    let server = |label: &str, p: &Option<Proxy>| match p {
        None => Row::missing(label, NOT_TOLD),
        Some(p) => match &p.server {
            Some(v) => Row::new(label, without_sign_in(v)).private_as(hidden(hosts(v))),
            None => Row::new(
                label,
                match (p.detect, p.script.is_some()) {
                    (false, false) => "none: connects directly",
                    (true, false) => "none fixed: automatic detection decides",
                    (false, true) => "none fixed: the proxy script decides",
                    (true, true) => "none fixed: automatic detection, then the proxy script decide",
                },
            ),
        },
    };
    let bypass = |label: &str, p: &Option<Proxy>| {
        let v = p.as_ref()?.bypass.as_ref()?;
        Some(
            Row::new(label, v.clone())
                .private_as(hidden(hosts(v)))
                .hint("Addresses reached directly, without the proxy."),
        )
    };
    let (user, service) = (&s.slow.user_proxy, &s.slow.service_proxy);
    let mut sec = Section::new("Proxy").key("proxy").row(
        server("Your proxy", user)
            .hint("A server between this PC and the internet, for browsers and most programs of your account. A name and a password set with it are never shown."),
    );
    if let Some(r) = bypass("Your proxy's exceptions", user) {
        sec = sec.row(r);
    }
    if let Some(u) = user {
        sec = sec
            .row(
                Row::new("Automatic detection", if u.detect { "on" } else { "off" })
                    .hint("Windows asks the network whether it has a proxy."),
            )
            .row(
                match &u.script {
                    Some(v) => Row::new("Proxy script", without_sign_in(v)).private(),
                    None => Row::new("Proxy script", "none"),
                }
                .hint("An address programs load their proxy settings from."),
            );
    }
    sec = sec.row(
        server("Services' proxy", service)
            .hint("The proxy Windows' own services use, Windows Update among them (WinHTTP)."),
    );
    if let Some(r) = bypass("Services' proxy's exceptions", service) {
        sec = sec.row(r);
    }
    sec
}

// ---- The adapters ----

/// An adapter with what the other sources say of it.
struct Card<'a> {
    s: &'a Snapshot,
    a: &'a Adapter,
    i: Option<&'a Interface>,
    d: Option<&'a NetDevice>,
    kind: Kind,
    /// The live values' reader was given up on.
    failed: bool,
}

impl<'a> Card<'a> {
    fn new(s: &'a Snapshot, a: &'a Adapter, failed: bool) -> Card<'a> {
        let i = s.interfaces.iter().flatten().find(|i| i.luid == a.luid);
        let d = s
            .slow
            .devices
            .iter()
            .flatten()
            .find(|d| same(&d.guid, &a.guid));
        Card {
            s,
            a,
            i,
            d,
            kind: kind(a, i, d),
            failed,
        }
    }

    fn up(&self) -> bool {
        self.a.oper == 1
    }

    /// Whether its card stands on its own: connected, and a real device, a VPN, or whatever
    /// leads out of this PC (a virtual switch the PC's own connection goes through).
    fn in_use(&self) -> bool {
        self.up()
            && (self.kind.is_real() || self.kind == Kind::Vpn || !self.a.gateways.is_empty())
            && self.kind != Kind::Loopback
    }

    fn order(&self) -> u8 {
        match (self.up(), self.a.gateways.is_empty()) {
            (true, false) => 0,
            (true, true) => 1,
            _ => 2,
        }
    }

    /// The metric Windows chooses among connections by: the smaller wins.
    fn metric(&self) -> u32 {
        if self.a.flags & IPV4 != 0 {
            self.a.metric4
        } else {
            self.a.metric6
        }
    }

    fn state(&self) -> String {
        match self.a.oper {
            1 => "connected".into(),
            2 | 7 => "disconnected".into(),
            3 => "testing".into(),
            5 => "waiting to connect".into(),
            6 => "not present".into(),
            _ => "state unknown".into(),
        }
    }

    /// The device's name, unless it is the connection's own: Windows describes a dial-up or
    /// VPN connection by the name its owner gave it.
    fn device_name(&self) -> &str {
        let d = self.a.description.trim();
        if d.is_empty() || self.a.if_type == 23 || same(d, self.a.name.trim()) {
            "a connection"
        } else {
            d
        }
    }

    fn icon(&self) -> String {
        self.d
            .map_or(icon::NET.to_string(), |d| icon::device(&d.instance))
    }

    fn section(&self) -> Section {
        let mut sec = Section::new(format!("{}: {}", self.kind.name(), self.device_name()))
            .key(format!("adapter {}", self.a.guid))
            .item_icon(self.icon());
        let mut chips = vec![
            Chip::on_off(self.state(), self.up()),
            Chip::plain(self.kind.name()),
        ];
        if let Some(l) = self.link() {
            chips.push(Chip::plain(l));
        }
        sec = sec.chips("Status", chips);
        for r in self.rows(true) {
            sec = sec.row(r);
        }
        sec
    }

    /// The link's speed, one way or both.
    fn link(&self) -> Option<String> {
        let i = self.i.filter(|_| self.up())?;
        let known = |b: u64| (b > 0 && b != u64::MAX).then_some(b);
        match (known(i.receive_bps), known(i.send_bps)) {
            (Some(r), Some(s)) if r != s => Some(format!(
                "{} receiving, {} sending",
                live::link(r),
                live::link(s)
            )),
            (Some(b), _) | (_, Some(b)) => Some(live::link(b)),
            _ => None,
        }
    }

    /// Every fact, in the groups `ipconfig` has and more. The rates' graphs only `with_graphs`.
    fn rows(&self, with_graphs: bool) -> Vec<Row> {
        let mut v = self.network_rows();
        v.extend(self.traffic_rows(with_graphs));
        if self.kind == Kind::Wifi {
            v.extend(self.wifi_rows());
        }
        v.extend(self.link_rows());
        v.extend(self.ipv4_rows());
        v.extend(self.ipv6_rows());
        v.extend(self.name_rows());
        v.extend(self.driver_rows());
        v
    }

    fn network_rows(&self) -> Vec<Row> {
        let mut v = vec![
            private(or_why("Name", Some(&self.a.name), NOT_TOLD))
                .hint("Windows' name for the connection, which you can change."),
        ];
        let slow = &self.s.slow;
        let profile = slow
            .profiles
            .iter()
            .flatten()
            .find(|p| same(&p.guid, &self.a.guid));
        let why = match (&slow.profiles, self.up()) {
            (None, _) => NOT_TOLD,
            (_, false) => "not connected",
            _ => "Windows knows no network on it",
        };
        v.push(
            private(or_why("Network", profile.map(|p| &p.name), why))
                .hint("The network it is connected to, as Windows remembers it."),
        );
        // Windows' category (public, private, domain) and that profile's place in PROFILES.
        let kind = profile.and_then(|p| match p.category {
            0 => Some(("Public", 2)),
            1 => Some(("Private", 1)),
            2 => Some(("Domain", 0)),
            _ => None,
        });
        v.push(
            match kind {
                Some((name, at)) => {
                    let set = slow.firewall.get(at).and_then(|f| f.on);
                    let wall = match (slow.firewall_service, set) {
                        (Some(false), _) => "firewall's service stopped",
                        (_, Some(true)) => "firewall on",
                        (_, Some(false)) => "firewall off",
                        (_, None) => "firewall's state not known",
                    };
                    debug_assert!(PROFILES[at].0.starts_with(name));
                    Row::new("Network type", format!("{name}, {wall}"))
                }
                None => Row::missing("Network type", why),
            }
            .hint("Public: other devices can't see this PC. Private: a network you trust. Domain: a company's. Each has its own firewall settings."),
        );
        v
    }

    fn traffic_rows(&self, with_graphs: bool) -> Vec<Row> {
        let mut v = vec![
            match self.link() {
                Some(l) => Row::new("Link speed", l),
                None if !self.up() => Row::missing("Link speed", "not connected"),
                None => Row::missing("Link speed", "its driver doesn't say"),
            }
            .hint(
                "The fastest the connection to the next device can go, not the internet's speed.",
            ),
        ];
        let Some(i) = self.i else {
            v.push(Row::missing("Receiving", NOT_TOLD));
            v.push(Row::missing("Sending", NOT_TOLD));
            return v;
        };
        let rates = self.s.rates.get(&self.a.luid);
        let waiting = if self.failed {
            summary::NOT_READ
        } else {
            "measuring..."
        };
        let one = |label: &str, now: Option<f64>, bps: u64| match now {
            None => Row::missing(label, waiting),
            Some(b) if bps > 0 && bps != u64::MAX && self.up() => {
                let share = b * 8.0 / bps as f64;
                let percent = share * 100.0;
                let of = if percent > 0.0 && percent < 1.0 {
                    "under 1 %".to_string()
                } else {
                    format!("{percent:.0} %")
                };
                Row::new(label, format!("{} ({of} of the link)", live::rate(b))).bar(share as f32)
            }
            Some(b) => Row::new(label, live::rate(b)),
        };
        v.push(one("Receiving", rates.map(|r| r.receive), i.receive_bps));
        v.push(one("Sending", rates.map(|r| r.send), i.send_bps));
        if with_graphs && let Some(r) = rates {
            for (label, l) in [
                ("Receiving, last minute", &r.received),
                ("Sending, last minute", &r.sent),
            ] {
                let top = l.iter().copied().fold(0.0, f64::max);
                let shares = l
                    .iter()
                    .map(|x| if top > 0.0 { (x / top) as f32 } else { 0.0 })
                    .collect();
                v.push(
                    Row::new(label, format!("at most {}", live::rate(top)))
                        .trend(shares)
                        .hint("Each second of the last minute, against the fastest one."),
                );
            }
        }
        let c = &i.counters;
        let total = |bytes: u64, packets: u64| {
            format!(
                "{} in {} packets",
                fmt::bytes(live::round_tenth(bytes)),
                grouped(packets)
            )
        };
        v.push(
            Row::new("Received", total(c.in_bytes, c.in_packets))
                .hint("Since the adapter was last started."),
        );
        v.push(
            Row::new("Sent", total(c.out_bytes, c.out_packets))
                .hint("Since the adapter was last started."),
        );
        let both = |r: u64, s: u64| format!("{} receiving, {} sending", grouped(r), grouped(s));
        v.push(
            Row::new("Errors", both(c.in_errors, c.out_errors))
                .hint("Packets that arrived damaged or couldn't be sent. Many of them point to a bad cable, port or signal."),
        );
        v.push(
            Row::new("Discarded", both(c.in_discards, c.out_discards))
                .hint("Good packets dropped, usually for lack of room."),
        );
        v
    }

    fn wifi_rows(&self) -> Vec<Row> {
        const LOCATION: &str = "Windows 11 tells this only to programs you let read your location, which Mister Cleaner doesn't ask for";
        let gated = self.s.build >= WIFI_ASKS_LOCATION;
        let found = match &self.s.wifi {
            Ok(l) => l
                .iter()
                .find(|w| same(&w.guid, &self.a.guid))
                .ok_or("Windows' Wi-Fi service doesn't list it".to_string()),
            Err(WifiError::Stopped) => Err("Windows' Wi-Fi service isn't running".into()),
            Err(WifiError::Missing) => Err("Windows has no Wi-Fi support installed".into()),
            Err(WifiError::Failed(n)) => Err(format!("Windows didn't answer (error {n})")),
        };
        let w = match found {
            Err(why) => return vec![Row::missing("Wi-Fi network", why)],
            Ok(w) if w.state != 1 => return vec![Row::missing("Wi-Fi network", "not connected")],
            Ok(w) => w,
        };
        let (c, q) = (w.connection.as_ref(), w.quality.as_ref());
        let or = |why: &'static str| {
            move |label: &str, v: Option<String>| match v {
                Some(v) => Row::new(label, v),
                None => Row::missing(label, why),
            }
        };
        let row = or(if gated { LOCATION } else { NOT_TOLD });
        // What the connection's quality tells needs no location: without it, that isn't why.
        let free = or("Windows or its driver doesn't say");
        let mut v = vec![
            private(match c.map(|c| ssid(&c.ssid)) {
                Some(None) => Row::missing("Wi-Fi network", "a hidden name"),
                n => row("Wi-Fi network", n.flatten()),
            })
            .hint("The Wi-Fi network's name (SSID)."),
            private(row("Wi-Fi access point", c.and_then(|c| mac(&c.bssid)))).hint(
                "The hardware address of the router or access point it is connected to (BSSID).",
            ),
        ];
        let links = q.map_or(&[][..], |q| &q.links);
        let quality = c
            .map(|c| c.quality)
            .or(q.map(|q| q.percent))
            .map(|p| p.min(100));
        let dbm = w.rssi.or_else(|| links.iter().map(|l| l.dbm).max());
        let signal = match (quality, dbm) {
            (Some(q), Some(d)) => Row::new("Wi-Fi signal", format!("{q} % ({d} dBm)")),
            (Some(q), None) => Row::new("Wi-Fi signal", format!("{q} %")),
            (None, Some(d)) => Row::new("Wi-Fi signal", format!("{d} dBm")),
            (None, None) => Row::missing("Wi-Fi signal", "its driver doesn't say"),
        }
        .hint("dBm measures its strength: -30 is excellent, -67 good, -80 weak.");
        v.push(match quality {
            Some(q) => signal.bar(q as f32 / 100.0),
            None => signal,
        });
        // Of several links, the one on the channel Windows names; with one, that one.
        let link = match w.channel {
            Some(n) => links
                .iter()
                .find(|l| channel(l.khz) == Some(n))
                .or(links.first().filter(|_| links.len() == 1)),
            None => links.first(),
        };
        let khz = c.and_then(|c| c.frequency_khz).or(link.map(|l| l.khz));
        v.push(
            match (w.channel.or_else(|| khz.and_then(channel)), khz.and_then(band)) {
                (Some(n), Some(b)) => Row::new("Wi-Fi channel", format!("{n} ({b})")),
                (Some(n), None) => Row::new("Wi-Fi channel", n.to_string()),
                (None, Some(b)) => Row::new("Wi-Fi channel", b),
                (None, None) => Row::missing("Wi-Fi channel", "its driver doesn't say"),
            }
            .hint("The slice of the radio band it uses. 2.4 GHz reaches further, 5 and 6 GHz are faster."),
        );
        if links.len() > 1 {
            let one = |l: &Link| {
                let band = band(l.khz).map(|b| format!("{b}, ")).unwrap_or_default();
                let at = match channel(l.khz) {
                    Some(n) => format!("channel {n}"),
                    None => format!("{} MHz", l.khz / 1000),
                };
                format!("{band}{at}, {} dBm", l.dbm)
            };
            v.push(
                Row::new(
                    "Wi-Fi links",
                    links.iter().map(one).collect::<Vec<_>>().join("; "),
                )
                .hint("Wi-Fi 7 can use several radio links at once."),
            );
        }
        v.push(free(
            "Wi-Fi standard",
            c.map(|c| c.phy)
                .or(q.map(|q| q.phy))
                .map(|n| phy(n).map_or_else(|| format!("unknown ({n})"), str::to_string)),
        ));
        v.push(
            row(
                "Wi-Fi security",
                c.map(|c| match cipher(c.cipher) {
                    Some(x) => format!("{}, {x}", security(c)),
                    None => security(c),
                }),
            )
            .hint("How devices sign in to it, and how what they send is encrypted."),
        );
        let rate = |kbps: u32| live::link(u64::from(kbps) * 1000);
        v.push(
            free(
                "Wi-Fi rate",
                c.map(|c| (c.receive_kbps, c.send_kbps))
                    .or(q.map(|q| (q.receive_kbps, q.send_kbps)))
                    .map(|(r, s)| format!("{} receiving, {} sending", rate(r), rate(s))),
            )
            .hint("What the radio link carries now; it changes with the signal."),
        );
        v
    }

    fn link_rows(&self) -> Vec<Row> {
        let a = self.a;
        let mut v = vec![
            match mac(&a.mac) {
                Some(m) => Row::new("MAC address", m).private(),
                None => Row::missing("MAC address", "none: it has no hardware address"),
            }
            .hint("The hardware address the adapter shows on its own network."),
        ];
        if let Some(own) = self.i.and_then(|i| mac(&i.permanent_mac))
            && mac(&a.mac).is_some_and(|m| m != own)
        {
            v.push(
                Row::new("MAC address, built in", own).private().hint(
                    "The one it was made with: it shows another now, set by you or at random.",
                ),
            );
        }
        v.push(match self.i.map(|i| i.media) {
            Some(1) => Row::new("Media", "connected"),
            Some(2) => Row::new("Media", "disconnected: no cable or network"),
            _ => Row::missing("Media", "its driver doesn't say"),
        });
        v.push(
            match a.mtu {
                0 | u32::MAX => Row::missing("MTU", "no limit set"),
                n => Row::new("MTU", format!("{n} bytes")),
            }
            .hint("The largest packet it sends in one piece."),
        );
        // IPv4's and IPv6's, once when they are the same.
        let both = |v4: u32, v6: u32| {
            let (on4, on6) = (a.flags & IPV4 != 0, a.flags & IPV6 != 0);
            match (on4, on6) {
                (true, true) if v4 != v6 => format!("{v4} (IPv4), {v6} (IPv6)"),
                (false, true) => v6.to_string(),
                _ => v4.to_string(),
            }
        };
        v.push(
            Row::new("Interface index", both(a.index4, a.index6))
                .hint("Its number in Windows' tables, the routes below among them."),
        );
        v.push(
            Row::new("Metric", both(a.metric4, a.metric6))
                .hint("Windows prefers the connection with the lowest."),
        );
        v.push(
            Row::new("GUID", a.guid.clone())
                .private()
                .hint("Windows' identifier for the connection, which its settings are kept under."),
        );
        v.push(
            Row::new("LUID", format!("0x{:016X}", a.luid))
                .private()
                .hint("Windows' own number for it."),
        );
        v
    }

    fn off(&self, protocol: &str) -> String {
        if self.up() {
            format!("none: {protocol} has no address on it")
        } else {
            "not connected".into()
        }
    }

    /// An address with its zone when it is link-local, as Windows writes it.
    fn scoped(&self, ip: &IpAddr) -> String {
        match ip {
            IpAddr::V6(v6) if v6.segments()[0] & 0xFFC0 == 0xFE80 => {
                format!("{ip}%{}", self.a.index6)
            }
            _ => ip.to_string(),
        }
    }

    fn gateways(&self, label: &str, v6: bool) -> Row {
        let l: Vec<String> = self
            .a
            .gateways
            .iter()
            .filter(|g| g.is_ipv6() == v6)
            .map(|g| self.scoped(g))
            .collect();
        if l.is_empty() {
            Row::missing(label, "none: it leads to its own network only")
        } else {
            private_list(label, &l)
        }
        .hint("The router that passes traffic on to other networks and the internet.")
    }

    fn ipv4_rows(&self) -> Vec<Row> {
        let a = self.a;
        if a.flags & IPV4 == 0 {
            return vec![Row::missing("IPv4 address", "IPv4 is turned off on it")];
        }
        let mut v: Vec<Row> = a
            .addresses
            .iter()
            .filter(|x| x.ip.is_ipv4())
            .map(|x| {
                let automatic = matches!(x.ip, IpAddr::V4(i) if i.is_link_local());
                let from = match (x.prefix_origin, x.suffix_origin) {
                    _ if automatic => ", given by Windows itself: no DHCP server answered",
                    (3, _) | (_, 3) => ", from DHCP",
                    (1, _) | (_, 1) => ", set by hand",
                    _ => "",
                };
                let rest = format!("/{}, mask {}{from}{}", x.prefix, subnet_mask(x.prefix), dad(x));
                Row::new("IPv4 address", format!("{}{rest}", x.ip))
                    .private_as(format!("{}{rest}", crate::copy::HIDDEN))
                    .hint("This PC's address on that network. The mask says which other addresses are on it too.")
            })
            .collect();
        if v.is_empty() {
            v.push(Row::missing("IPv4 address", self.off("IPv4")));
        }
        v.push(self.gateways("IPv4 gateway", false));
        let on = a.flags & DHCP4 != 0;
        v.push(
            Row::new(
                "DHCP",
                if on {
                    "on"
                } else {
                    "off: its address is set by hand"
                },
            )
            .hint("The network gives this PC its address and settings by itself."),
        );
        if on {
            v.push(match a.dhcp4.filter(|_| self.up()) {
                Some(ip) => Row::new("DHCP server", ip.to_string()).private(),
                None if self.up() => Row::missing("DHCP server", "none answered"),
                None => Row::missing("DHCP server", "not connected"),
            });
        }
        let reg = self.s.slow.reg.get(&a.guid);
        if let Some(r) = reg.filter(|_| on && self.up() && a.dhcp4.is_some()) {
            v.push(match r.lease_from_text {
                Some(t) => Row::new("DHCP lease from", t.text()),
                None => Row::missing("DHCP lease from", NOT_TOLD),
            });
            let left = r.lease_until.map(|t| t - self.s.at);
            // Windows writes the last second it can count to for a lease that never ends.
            let row = match (r.lease_until_text, left) {
                _ if r.lease_until == Some(i64::from(i32::MAX)) => {
                    Row::new("DHCP lease until", "no end")
                }
                (Some(t), Some(l)) if l > 0 => Row::new(
                    "DHCP lease until",
                    format!("{} ({} left)", t.text(), live::uptime(l as u64)),
                ),
                (Some(t), _) => Row::new("DHCP lease until", format!("{} (over)", t.text())),
                _ => Row::missing("DHCP lease until", NOT_TOLD),
            };
            let whole = match (r.lease_from, r.lease_until) {
                (Some(f), Some(u)) if u > f && u != i64::from(i32::MAX) => Some((u - f) as f32),
                _ => None,
            };
            let row = match (whole, left) {
                (Some(w), Some(l)) if l > 0 => row.bar(l as f32 / w),
                _ => row,
            };
            v.push(
                row.hint("How long the address is this PC's; Windows renews it halfway through."),
            );
        }
        if let Some(c) = reg.and_then(|r| r.class_id.as_ref()) {
            v.push(Row::new("DHCP class ID", c.clone()).private());
        }
        if let Some(r) = reg {
            v.push(
                Row::new(
                    "Automatic IPv4 address",
                    if r.autoconfiguration {
                        "allowed"
                    } else {
                        "off"
                    },
                )
                .hint("Windows gives itself an address (169.254...) when no DHCP server answers."),
            );
        }
        v
    }

    fn ipv6_rows(&self) -> Vec<Row> {
        let a = self.a;
        if a.flags & IPV6 == 0 {
            return vec![Row::missing("IPv6 address", "IPv6 is turned off on it")];
        }
        let mut v: Vec<Row> = a
            .addresses
            .iter()
            .filter(|x| x.ip.is_ipv6())
            .map(|x| {
                let kind = v6_kind(x);
                let rest = format!("/{}, {}{}", x.prefix, lifetimes(x), dad(x));
                Row::new(
                    format!("IPv6 {kind} address"),
                    format!("{}{rest}", self.scoped(&x.ip)),
                )
                .private_as(format!("{}{rest}", crate::copy::HIDDEN))
                .hint(match kind {
                    "global" => "Reachable from the whole internet, if a firewall lets it.",
                    "temporary" => {
                        "Made up at random and changed often, so sites can't follow this PC by it."
                    }
                    "link-local" => "Works on its own network only; every IPv6 adapter has one.",
                    "unique local" => "Private to a home or a company, as 192.168... is in IPv4.",
                    "Teredo" | "6to4" => "IPv6 carried over IPv4.",
                    _ => "An IPv6 address.",
                })
            })
            .collect();
        if v.is_empty() {
            v.push(Row::missing("IPv6 address", self.off("IPv6")));
        }
        v.push(self.gateways("IPv6 gateway", true));
        v.push(match a.dhcp6 {
            Some(ip) => Row::new("DHCPv6 server", self.scoped(&ip)).private(),
            None => Row::missing(
                "DHCPv6 server",
                "none: the router gives the addresses, or nobody",
            ),
        });
        v.push(
            if a.iaid == 0 {
                Row::missing("DHCPv6 IAID", "not set")
            } else {
                Row::new("DHCPv6 IAID", a.iaid.to_string()).private()
            }
            .hint("The number this adapter gives itself when it asks a DHCPv6 server."),
        );
        v.push(
            if a.duid.is_empty() {
                Row::missing("DHCPv6 client DUID", "not set")
            } else {
                let made = duid_kind(&a.duid).map_or(String::new(), |k| format!(" ({k})"));
                Row::new("DHCPv6 client DUID", format!("{}{made}", dashed(&a.duid)))
                    .private_as(format!("{}{made}", crate::copy::HIDDEN))
            }
            .hint("The identifier this PC gives DHCPv6 servers, and what it was made from."),
        );
        v
    }

    fn name_rows(&self) -> Vec<Row> {
        let a = self.a;
        let list = |l: &[IpAddr]| l.iter().map(|x| self.scoped(x)).collect::<Vec<_>>();
        let none = if self.up() {
            "none set"
        } else {
            "not connected"
        };
        let mut v = vec![
            if a.dns.is_empty() {
                Row::missing("DNS servers", none)
            } else {
                private_list("DNS servers", &list(&a.dns))
            }
            .hint("They turn names (example.com) into addresses."),
            private(or_why("DNS suffix", Some(&a.suffix), none)).hint(
                "The connection's own ending for names, from its DHCP server or set by hand.",
            ),
        ];
        if !a.suffixes.is_empty() {
            v.push(private_list("DNS suffixes searched", &a.suffixes));
        }
        v.push(
            Row::new(
                "DNS registration",
                match (a.flags & DDNS != 0, a.flags & REGISTER_SUFFIX != 0) {
                    (false, _) => "off",
                    (true, false) => "on",
                    (true, true) => "on, with the connection's suffix too",
                },
            )
            .hint("Windows tells the network's DNS server this PC's name and address."),
        );
        v.push(
            if a.wins.is_empty() {
                Row::missing("WINS servers", "none set")
            } else {
                private_list("WINS servers", &list(&a.wins))
            }
            .hint("Old servers for NetBIOS names, rare today."),
        );
        let how = match self.s.slow.reg.get(&a.guid).and_then(|r| r.netbios) {
            Some(1 | 2) => "set by hand",
            _ => "as DHCP or Windows decides",
        };
        let on = if a.flags & NETBIOS != 0 { "on" } else { "off" };
        v.push(
            Row::new("NetBIOS over TCP/IP", format!("{on} ({how})"))
                .hint("An old way for PCs on one network to find each other by name."),
        );
        v
    }

    fn driver_rows(&self) -> Vec<Row> {
        match self.d {
            Some(d) => driver_rows(d),
            None => vec![Row::missing(
                "Driver",
                "none of its own: Windows lists no device for it",
            )],
        }
    }
}

fn driver_rows(d: &NetDevice) -> Vec<Row> {
    let driver = match (&d.service, &d.inf) {
        (Some(s), Some(i)) => Some(format!("{s} ({i})")),
        (Some(s), None) => Some(s.clone()),
        (None, i) => i.clone(),
    };
    let date = d.date.map(|t| crate::os::hotfix_date(&format!("{t:016x}")));
    let mut v = vec![
        or_why("Driver", driver.as_ref(), "none installed"),
        or_why("Driver version", d.version.as_ref(), NOT_TOLD),
        or_why("Driver date", date.as_ref(), NOT_TOLD),
        or_why("Driver provider", d.provider.as_ref(), NOT_TOLD),
        or_why("Maker", d.maker.as_ref(), NOT_TOLD),
    ];
    if d.problem != 0 {
        v.push(Row::new(
            "Problem",
            match d.problem {
                22 => "disabled (code 22)".to_string(),
                n => format!("it doesn't work (Device Manager's code {n})"),
            },
        ));
    }
    v
}

/// Devices not among Windows' adapters: disabled, not working, or a card TCP/IP doesn't use (one
/// that serves a virtual switch). What software makes, such as Windows' own miniports, is only
/// listed when it doesn't work.
fn unlisted_devices(s: &Snapshot) -> Vec<&NetDevice> {
    s.slow
        .devices
        .iter()
        .flatten()
        .filter(|d| d.problem != 0 || (s.adapters.is_some() && !made_by_software(&d.instance)))
        .filter(|d| !s.adapters.iter().flatten().any(|a| same(&a.guid, &d.guid)))
        .collect()
}

/// The adapters not in use, folded under how many of each there are.
fn others(cards: &[Card], devices: &[&NetDevice]) -> Section {
    let n = cards.len() + devices.len();
    let count = |f: &dyn Fn(&Card) -> bool| cards.iter().filter(|c| f(c)).count();
    let disabled = devices.iter().filter(|d| d.problem == 22).count();
    let unused = devices.iter().filter(|d| d.problem == 0).count();
    // Each counted once: by what it is when software makes it, else by its state.
    let parts = [
        (
            count(&|c| matches!(c.kind, Kind::Virtual | Kind::Vpn)),
            "virtual",
        ),
        (count(&|c| c.kind == Kind::Tunnel), "tunnel"),
        (count(&|c| c.kind == Kind::Loopback), "loopback"),
        (count(&|c| c.kind.is_real()), "disconnected"),
        (disabled, "disabled"),
        (devices.len() - disabled - unused, "not working"),
        (unused, "not used by TCP/IP"),
    ];
    let parts: Vec<String> = parts
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect();
    let mut sec = Section::new(format!(
        "{} ({})",
        fmt::count(n, "more adapter", "more adapters"),
        parts.join(", ")
    ))
    .key("others")
    .closed();
    for c in cards {
        sec = sec.row(
            Row::new(
                "Adapter",
                format!("{} ({}, {})", c.device_name(), c.kind.name(), c.state()),
            )
            .icon(c.icon()),
        );
        for r in c.rows(false) {
            sec = sec.row(r);
        }
    }
    for d in devices {
        let state = match d.problem {
            0 => "not used by TCP/IP",
            22 => "disabled",
            _ => "not working",
        };
        sec = sec
            .row(
                Row::new("Adapter", format!("{} ({state})", d.name))
                    .icon(icon::device(&d.instance)),
            )
            .row(private(or_why("Name", d.connection.as_ref(), NOT_TOLD)));
        for r in driver_rows(d) {
            sec = sec.row(r);
        }
    }
    sec
}

/// "1,234,567".
fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (k, c) in s.chars().enumerate() {
        if k > 0 && (s.len() - k).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// What is wrong with an address, if anything (`NL_DAD_STATE`).
fn dad(a: &Address) -> &'static str {
    match a.dad {
        0 => ", not valid",
        1 => ", being checked",
        2 => ", another device has it too",
        3 if a.ip.is_ipv4() => ", no longer preferred",
        _ => "",
    }
}

/// "valid 1 day 0 h 0 min, preferred 4 h 0 min", "no time limit".
fn lifetimes(a: &Address) -> String {
    let left = |s: u32| live::uptime(u64::from(s));
    match (a.valid, a.preferred) {
        (u32::MAX, u32::MAX) => "no time limit".into(),
        (u32::MAX, 0) => "no time limit, no longer preferred".into(),
        (v, 0) => format!("valid {}, no longer preferred", left(v)),
        (u32::MAX, p) => format!("preferred {}", left(p)),
        (v, u32::MAX) => format!("valid {}", left(v)),
        (v, p) => format!("valid {}, preferred {}", left(v), left(p)),
    }
}

// ---- The tables ----

/// An interface in a table: its kind and index, which its card shows too.
fn interface(s: &Snapshot, index: u32) -> String {
    let a = s
        .adapters
        .iter()
        .flatten()
        .find(|a| a.index4 == index || a.index6 == index);
    match a {
        Some(a) => format!("{} ({index})", Card::new(s, a, false).kind.name()),
        None => index.to_string(),
    }
}

/// What a column of addresses sorts by: each one's place among them. (An IPv6 address is too long
/// to be such a number itself.) None for a cell that has words instead.
fn places<T: Ord + Copy>(cells: &[Option<T>]) -> Vec<Option<f64>> {
    let mut all: Vec<T> = cells.iter().flatten().copied().collect();
    all.sort_unstable();
    all.dedup();
    let place = |v: &T| all.binary_search(v).ok().map(|n| n as f64);
    cells.iter().map(|c| c.as_ref().and_then(place)).collect()
}

/// `n` rows were left out of a table: how many more there are.
fn more(sec: Section, n: usize) -> Section {
    if n > MAX_ROWS {
        sec.row(Row::new("Not listed", format!("{} more", n - MAX_ROWS)))
    } else {
        sec
    }
}

fn routes(s: &Snapshot, v6: bool) -> Section {
    let name = if v6 { "IPv6" } else { "IPv4" };
    let sec = Section::new(format!("Routes, {name}")).key(format!("routes {name}"));
    let Some(all) = &s.routes else {
        return sec.row(Row::missing("Routes", NOT_LISTED));
    };
    let list: Vec<&Route> = all
        .iter()
        .filter(|r| r.destination.is_ipv6() == v6)
        .collect();
    if list.is_empty() {
        return sec.row(Row::missing("Routes", format!("none: {name} isn't in use")));
    }
    // The metric Windows compares: the route's and its interface's together.
    let metric = |r: &Route| {
        let own = s
            .adapters
            .iter()
            .flatten()
            .find(|a| if v6 { a.index6 } else { a.index4 } == r.index)
            .map_or(0, |a| if v6 { a.metric6 } else { a.metric4 });
        u64::from(r.metric) + u64::from(own)
    };
    let shown = &list[..list.len().min(MAX_ROWS)];
    let rows = shown
        .iter()
        .map(|r| {
            vec![
                format!("{}/{}", r.destination, r.prefix),
                if r.gateway.is_unspecified() {
                    "on this link".into()
                } else {
                    r.gateway.to_string()
                },
                interface(s, r.index),
                metric(r).to_string(),
                route_from(r.origin, r.protocol).into(),
            ]
        })
        .collect();
    let destinations: Vec<_> = shown
        .iter()
        .map(|r| Some((r.destination, r.prefix)))
        .collect();
    let gateways: Vec<_> = shown
        .iter()
        .map(|r| Some(r.gateway).filter(|g| !g.is_unspecified()))
        .collect();
    let mut t = Table::new(
        vec![
            Column::new("Destination")
                .fill()
                .hint("Which addresses the route is for: an address and how many of its first bits count (0.0.0.0/0 is every address)."),
            Column::new("Gateway").hint("The router they are reached through."),
            Column::new("Interface").hint("The adapter used, by its kind and interface index."),
            Column::new("Metric")
                .right()
                .hint("When two routes fit equally well, the lower wins."),
            Column::new("From").hint("Who set the route."),
        ],
        rows,
    )
    .source("Windows")
    .column_keys(0, places(&destinations))
    .column_keys(1, places(&gateways))
    .column_keys(3, shown.iter().map(|r| Some(metric(r) as f64)));
    for (n, r) in shown.iter().enumerate() {
        if !everyones(r.destination, r.prefix) {
            t = t.private_cell(n, 0);
        }
        if !r.gateway.is_unspecified() {
            t = t.private_cell(n, 1);
        }
    }
    more(sec.table(t), list.len())
}

fn neighbours(s: &Snapshot) -> Section {
    let sec = Section::new("Neighbours").key("neighbours");
    let Some(all) = &s.neighbours else {
        return sec.row(Row::missing("Neighbours", NOT_LISTED));
    };
    // Windows keeps an entry per multicast group and broadcast address: no device's.
    let device = |n: &&Neighbour| {
        !n.ip.is_multicast() && !(n.mac.len() == 6 && n.mac.iter().all(|&b| b == 0xFF))
    };
    let list: Vec<&Neighbour> = all.iter().filter(device).collect();
    let left_out = all.len() - list.len();
    let mut sec = if list.is_empty() {
        sec.row(Row::missing("Neighbours", "none seen lately"))
    } else {
        let shown = &list[..list.len().min(MAX_ROWS)];
        let rows = shown
            .iter()
            .map(|n| {
                let state = match n.state {
                    0 => "unreachable",
                    1 => "being looked for",
                    2 | 3 => "being checked",
                    4 => "seen before",
                    5 => "reachable",
                    6 => "permanent",
                    _ => "unknown",
                };
                vec![
                    n.ip.to_string(),
                    mac(&n.mac).unwrap_or_else(|| "not found".into()),
                    if n.router {
                        format!("{state}, router")
                    } else {
                        state.into()
                    },
                    interface(s, n.index),
                ]
            })
            .collect();
        let t = Table::new(
            vec![
                Column::new("Address").private().fill(),
                Column::new("MAC address").private(),
                Column::new("State").hint("Whether the device answered lately."),
                Column::new("Interface")
                    .hint("The adapter it is on, by its kind and interface index."),
            ],
            rows,
        )
        .source("Windows")
        .column_keys(
            0,
            places(&shown.iter().map(|n| Some(n.ip)).collect::<Vec<_>>()),
        );
        more(sec.table(t), list.len())
    };
    if left_out > 0 {
        sec = sec.row(Row::new(
            "Not listed",
            format!("{} multicast and broadcast entries", left_out),
        ));
    }
    sec
}
