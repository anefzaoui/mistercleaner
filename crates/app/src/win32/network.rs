//! What the Network page asks Windows (#77; mcl-sysinfo's network.rs, whose field list says
//! where each value comes from). Only reads, and no request on the network: the adapters, routes
//! and neighbours from IP Helper's tables, the network list over COM, the devices from SetupAPI,
//! the proxies as they are set, and Wi-Fi's state.
//!
//! Every function here is in a DLL and export Windows 7 SP1 has. wlanapi.dll is loaded at run
//! time all the same: some Server editions have none, and an import would keep the app from
//! starting there. No Wi-Fi scan is asked for, and no saved profile (where the passwords are) is
//! ever opened.

use std::ffi::{CStr, c_void};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr::{null, null_mut};

use mcl_sysinfo::cpu::RegValue;
use mcl_sysinfo::network::{
    Adapter, Address, Counters, Interface, Neighbour, NetDevice, NetSystem, Params, Profile, Proxy,
    Route, Wifi, WifiConnection, WifiError, quality,
};
use mcl_sysinfo::os::{OsSystem, Stamp};
use mcl_sysinfo::os_more::Firewall;
use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, GlobalFree, HANDLE};
use windows_sys::Win32::NetworkManagement::IpHelper as ip;
use windows_sys::Win32::NetworkManagement::WiFi as wlan;
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6, SOCKADDR_INET,
    SOCKET_ADDRESS,
};
use windows_sys::core::{GUID, PWSTR};

use super::{OsWin, icon};

/// The most entries read from any list Windows gives (a damaged one could go on for ever).
const MAX: usize = 4096;

/// A text pointer Windows gave, copied (64 K characters at most).
fn text(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0;
    // SAFETY: a NUL-terminated string Windows wrote: read up to its end.
    while n < 1 << 16 && unsafe { *p.add(n) } != 0 {
        n += 1;
    }
    // SAFETY: the `n` characters just read.
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, n) })
}

/// "{4D36E972-E325-11CE-BFC1-08002BE10318}".
fn guid_text(g: &GUID) -> String {
    let d = g.data4;
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1, g.data2, g.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
    )
}

/// The address in a socket address of `len` bytes.
fn address(p: *const SOCKADDR, len: usize) -> Option<IpAddr> {
    if p.is_null() || len < 2 {
        return None;
    }
    // SAFETY: at least the family's two bytes are there.
    let family = unsafe { p.cast::<u16>().read_unaligned() };
    if family == AF_INET && len >= std::mem::size_of::<SOCKADDR_IN>() {
        // SAFETY: an IPv4 socket address, whole.
        let a = unsafe { p.cast::<SOCKADDR_IN>().read_unaligned() };
        // SAFETY: a union of the same four bytes.
        let n = unsafe { a.sin_addr.S_un.S_addr };
        Some(IpAddr::V4(Ipv4Addr::from(n.to_ne_bytes())))
    } else if family == AF_INET6 && len >= std::mem::size_of::<SOCKADDR_IN6>() {
        // SAFETY: an IPv6 socket address, whole.
        let a = unsafe { p.cast::<SOCKADDR_IN6>().read_unaligned() };
        // SAFETY: a union of the same sixteen bytes.
        let b = unsafe { a.sin6_addr.u.Byte };
        Some(IpAddr::V6(Ipv6Addr::from(b)))
    } else {
        None
    }
}

fn socket(s: &SOCKET_ADDRESS) -> Option<IpAddr> {
    address(s.lpSockaddr, usize::try_from(s.iSockaddrLength).ok()?)
}

fn inet(s: &SOCKADDR_INET) -> Option<IpAddr> {
    let p: *const SOCKADDR_INET = s;
    address(p.cast(), std::mem::size_of::<SOCKADDR_INET>())
}

/// Follows a list Windows linked by its `next`, [`MAX`] entries at most.
///
/// # Safety
/// `first` is null or starts a list whose entries all live as long as the result is used, each
/// `next` null or another of them.
unsafe fn linked<'a, T: 'a>(
    first: *const T,
    next: impl Fn(&T) -> *const T + 'a,
) -> impl Iterator<Item = &'a T> + 'a {
    // SAFETY: as the caller promises.
    let mut at = unsafe { first.as_ref() };
    std::iter::from_fn(move || {
        let now = at?;
        // SAFETY: as the caller promises.
        at = unsafe { next(now).as_ref() };
        Some(now)
    })
    .take(MAX)
}

/// Every adapter TCP/IP is on, as `ipconfig /all` lists them, and the loopback one.
fn adapters() -> Option<Vec<Adapter>> {
    use ip::{
        GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_INCLUDE_WINS_INFO, GAA_FLAG_SKIP_ANYCAST,
        GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    let flags = GAA_FLAG_INCLUDE_GATEWAYS
        | GAA_FLAG_INCLUDE_WINS_INFO
        | GAA_FLAG_SKIP_ANYCAST
        | GAA_FLAG_SKIP_MULTICAST;
    let mut len = 32 * 1024u32;
    // The list can grow between two calls.
    for _ in 0..4 {
        // Eight-byte units, for the structures' alignment.
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        len = (buf.len() * 8) as u32;
        let first = buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `buf` has the `len` bytes given.
        let r = unsafe { GetAdaptersAddresses(AF_UNSPEC as u32, flags, null(), first, &mut len) };
        match r {
            0 => {
                // SAFETY: the call filled `buf` with a linked list that lives in it.
                let list = unsafe { linked(first.cast_const(), |a| a.Next.cast_const()) };
                return Some(list.map(adapter).collect());
            }
            // ERROR_NO_DATA: no adapter at all.
            232 => return Some(Vec::new()),
            ERROR_BUFFER_OVERFLOW if len < 16 << 20 => {}
            _ => return None,
        }
    }
    None
}

/// One of `GetAdaptersAddresses`' entries, copied.
fn adapter(a: &ip::IP_ADAPTER_ADDRESSES_LH) -> Adapter {
    // SAFETY (all of this function's lists): they live in the same buffer as `a`.
    let addresses = unsafe { linked(a.FirstUnicastAddress.cast_const(), |x| x.Next.cast_const()) };
    // SAFETY: as above.
    let gateways = unsafe { linked(a.FirstGatewayAddress.cast_const(), |x| x.Next.cast_const()) };
    // SAFETY: as above.
    let dns = unsafe {
        linked(a.FirstDnsServerAddress.cast_const(), |x| {
            x.Next.cast_const()
        })
    };
    // SAFETY: as above.
    let wins = unsafe {
        linked(a.FirstWinsServerAddress.cast_const(), |x| {
            x.Next.cast_const()
        })
    };
    // SAFETY: as above.
    let suffixes = unsafe { linked(a.FirstDnsSuffix.cast_const(), |x| x.Next.cast_const()) };
    let guid = if a.AdapterName.is_null() {
        String::new()
    } else {
        // SAFETY: a NUL-terminated name in the same buffer.
        unsafe { CStr::from_ptr(a.AdapterName.cast()) }
            .to_string_lossy()
            .into_owned()
    };
    let bytes = |b: &[u8], n: u32| b[..(n as usize).min(b.len())].to_vec();
    Adapter {
        guid,
        // SAFETY: a union of a number and its parts; the number is always valid.
        luid: unsafe { a.Luid.Value },
        name: text(a.FriendlyName),
        description: text(a.Description),
        mac: bytes(&a.PhysicalAddress, a.PhysicalAddressLength),
        // SAFETY: a union of the flags as a number and as bits.
        flags: unsafe { a.Anonymous2.Flags },
        if_type: a.IfType,
        oper: a.OperStatus,
        mtu: a.Mtu,
        // SAFETY: a union of the length with the index, and an alignment filler.
        index4: unsafe { a.Anonymous1.Anonymous.IfIndex },
        index6: a.Ipv6IfIndex,
        metric4: a.Ipv4Metric,
        metric6: a.Ipv6Metric,
        addresses: addresses
            .filter_map(|x| {
                Some(Address {
                    ip: socket(&x.Address)?,
                    prefix: x.OnLinkPrefixLength,
                    prefix_origin: x.PrefixOrigin,
                    suffix_origin: x.SuffixOrigin,
                    dad: x.DadState,
                    valid: x.ValidLifetime,
                    preferred: x.PreferredLifetime,
                })
            })
            .collect(),
        gateways: gateways.filter_map(|x| socket(&x.Address)).collect(),
        dns: dns.filter_map(|x| socket(&x.Address)).collect(),
        wins: wins.filter_map(|x| socket(&x.Address)).collect(),
        suffix: text(a.DnsSuffix),
        suffixes: suffixes
            .map(|x| icon::until_nul(&x.String))
            .filter(|s| !s.is_empty())
            .collect(),
        dhcp4: socket(&a.Dhcpv4Server),
        dhcp6: socket(&a.Dhcpv6Server),
        duid: bytes(&a.Dhcpv6ClientDuid, a.Dhcpv6ClientDuidLength),
        iaid: a.Dhcpv6Iaid,
    }
}

/// A table IP Helper made, freed when dropped.
struct MibTable<T>(*mut T);

impl<T> MibTable<T> {
    /// `get` fills the pointer it is given.
    fn new(get: impl FnOnce(*mut *mut T) -> u32) -> Option<MibTable<T>> {
        let mut p = null_mut();
        let r = get(&mut p);
        (r == 0 && !p.is_null()).then_some(MibTable(p))
    }
}

impl<T> Drop for MibTable<T> {
    fn drop(&mut self) {
        // SAFETY: a table IP Helper made, freed once.
        unsafe { ip::FreeMibTable(self.0.cast()) };
    }
}

fn interfaces() -> Option<Vec<Interface>> {
    // SAFETY: the pointer receives a table MibTable frees.
    let t = MibTable::new(|p| unsafe { ip::GetIfTable2(p) })?;
    // SAFETY: `NumEntries` rows follow the count.
    let rows =
        unsafe { std::slice::from_raw_parts((*t.0).Table.as_ptr(), (*t.0).NumEntries as usize) };
    let list = rows.iter().take(MAX).map(|r| {
        let n = (r.PhysicalAddressLength as usize).min(r.PermanentPhysicalAddress.len());
        Interface {
            // SAFETY: a union of a number and its parts; the number is always valid.
            luid: unsafe { r.InterfaceLuid.Value },
            index: r.InterfaceIndex,
            hardware: r.InterfaceAndOperStatusFlags._bitfield & 1 != 0,
            medium: r.PhysicalMediumType,
            media: r.MediaConnectState,
            permanent_mac: r.PermanentPhysicalAddress[..n].to_vec(),
            receive_bps: r.ReceiveLinkSpeed,
            send_bps: r.TransmitLinkSpeed,
            counters: Counters {
                in_bytes: r.InOctets,
                out_bytes: r.OutOctets,
                in_packets: r.InUcastPkts.saturating_add(r.InNUcastPkts),
                out_packets: r.OutUcastPkts.saturating_add(r.OutNUcastPkts),
                in_errors: r.InErrors,
                out_errors: r.OutErrors,
                in_discards: r.InDiscards,
                out_discards: r.OutDiscards,
            },
        }
    });
    Some(list.collect())
}

fn routes() -> Option<Vec<Route>> {
    // SAFETY: the pointer receives a table MibTable frees.
    let t = MibTable::new(|p| unsafe { ip::GetIpForwardTable2(AF_UNSPEC, p) })?;
    // SAFETY: `NumEntries` rows follow the count.
    let rows =
        unsafe { std::slice::from_raw_parts((*t.0).Table.as_ptr(), (*t.0).NumEntries as usize) };
    let list = rows.iter().take(MAX).filter_map(|r| {
        Some(Route {
            destination: inet(&r.DestinationPrefix.Prefix)?,
            prefix: r.DestinationPrefix.PrefixLength,
            gateway: inet(&r.NextHop)?,
            index: r.InterfaceIndex,
            metric: r.Metric,
            origin: r.Origin,
            protocol: r.Protocol,
        })
    });
    Some(list.collect())
}

fn neighbours() -> Option<Vec<Neighbour>> {
    // SAFETY: the pointer receives a table MibTable frees.
    let t = MibTable::new(|p| unsafe { ip::GetIpNetTable2(AF_UNSPEC, p) })?;
    // SAFETY: `NumEntries` rows follow the count.
    let rows =
        unsafe { std::slice::from_raw_parts((*t.0).Table.as_ptr(), (*t.0).NumEntries as usize) };
    let list = rows.iter().take(MAX).filter_map(|r| {
        let n = (r.PhysicalAddressLength as usize).min(r.PhysicalAddress.len());
        Some(Neighbour {
            ip: inet(&r.Address)?,
            mac: r.PhysicalAddress[..n].to_vec(),
            index: r.InterfaceIndex,
            state: r.State,
            // SAFETY: a union of the flags as a byte and as bits (IsRouter is the first).
            router: unsafe { r.Anonymous.Flags } & 1 != 0,
        })
    });
    Some(list.collect())
}

fn params() -> Option<Params> {
    let mut len = 0u32;
    // SAFETY: no buffer: asks for the size only.
    let r = unsafe { ip::GetNetworkParams(null_mut(), &mut len) };
    if r != ERROR_BUFFER_OVERFLOW || len > 1 << 20 {
        return None;
    }
    let size = (len as usize).max(std::mem::size_of::<ip::FIXED_INFO_W2KSP1>());
    let mut buf = vec![0u64; size.div_ceil(8)];
    let mut len = (buf.len() * 8) as u32;
    let p = buf.as_mut_ptr().cast::<ip::FIXED_INFO_W2KSP1>();
    // SAFETY: `buf` has the `len` bytes given, at least one whole structure.
    if unsafe { ip::GetNetworkParams(p, &mut len) } != 0 {
        return None;
    }
    // SAFETY: the structure the call filled, aligned to eight bytes.
    let f = unsafe { &*p };
    Some(Params {
        node_type: f.NodeType,
        routing: f.EnableRouting != 0,
        wins_proxy: f.EnableProxy != 0,
    })
}

/// Reads each connection `next` gives. One that can't be read, such as one that has just gone,
/// is left out: the others stay.
fn each<T, E: std::fmt::Display>(
    next: impl FnMut() -> Option<T>,
    read: impl Fn(T) -> Result<Profile, E>,
) -> Vec<Profile> {
    std::iter::from_fn(next)
        .take(256)
        .filter_map(|c| {
            read(c)
                .inspect_err(|e| tracing::warn!("System Info: a network couldn't be read: {e}"))
                .ok()
        })
        .collect()
}

/// The networks Windows is connected to (its Network List Manager, over COM).
fn profiles() -> Option<Vec<Profile>> {
    use windows::Win32::Networking::NetworkListManager::{
        INetworkConnection, INetworkListManager, NetworkListManager,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
    let mut out: Vec<Profile> = Vec::new();
    let list = &mut out;
    // What is read is copied into `out` as plain text and numbers: nothing of COM's leaves.
    super::with_com(|| {
        // SAFETY: COM is started (`with_com`); every interface is released before it ends.
        unsafe {
            let manager: INetworkListManager =
                CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)?;
            let all = manager.GetNetworkConnections()?;
            let next = || {
                let mut next: [Option<INetworkConnection>; 1] = [None];
                all.Next(&mut next, None).ok()?;
                next[0].take()
            };
            let read = |c: INetworkConnection| -> windows::core::Result<Profile> {
                let network = c.GetNetwork()?;
                let g = c.GetAdapterId()?;
                Ok(Profile {
                    guid: guid_text(&GUID {
                        data1: g.data1,
                        data2: g.data2,
                        data3: g.data3,
                        data4: g.data4,
                    }),
                    name: network.GetName()?.to_string(),
                    category: network.GetCategory()?.0,
                    connectivity: c.GetConnectivity()?.0,
                })
            };
            *list = each(next, read);
        }
        Ok(())
    })
    .inspect_err(|e| tracing::warn!("System Info: the network list couldn't be read: {e}"))
    .ok()?;
    Some(out)
}

/// Every network adapter Device Manager lists as present, disabled ones too.
fn devices() -> Option<Vec<NetDevice>> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DIGCF_PRESENT, SP_DEVINFO_DATA, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
        SetupDiGetDeviceInstanceIdW,
    };
    use windows_sys::Win32::Devices::Properties::{
        DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_Driver, DEVPKEY_Device_DriverDate,
        DEVPKEY_Device_DriverInfPath, DEVPKEY_Device_DriverProvider, DEVPKEY_Device_DriverVersion,
        DEVPKEY_Device_FriendlyName, DEVPKEY_Device_Manufacturer, DEVPKEY_Device_ProblemCode,
        DEVPKEY_Device_Service, DEVPROP_TYPE_FILETIME,
    };
    use windows_sys::Win32::Foundation::DEVPROPKEY;
    // The network adapters' device class.
    let class = GUID::from_u128(0x4d36e972_e325_11ce_bfc1_08002be10318);
    // SAFETY: the class' present devices, no window.
    let list =
        icon::dev_list(unsafe { SetupDiGetClassDevsW(&class, null(), null_mut(), DIGCF_PRESENT) })?;
    let mut out = Vec::new();
    for i in 0..MAX as u32 {
        let mut d = SP_DEVINFO_DATA {
            cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: d's size is set; the call fails past the last member.
        if unsafe { SetupDiEnumDeviceInfo(list.0, i, &mut d) } == 0 {
            break;
        }
        let mut buf = [0u16; 512];
        // SAFETY: buf's length in characters is given.
        let ok = unsafe {
            SetupDiGetDeviceInstanceIdW(list.0, &d, buf.as_mut_ptr(), buf.len() as u32, null_mut())
        };
        if ok == 0 {
            continue;
        }
        let prop = |key: &DEVPROPKEY| super::device_property(list.0, &d, key);
        let text = |key: &DEVPROPKEY| prop(key).and_then(|(t, b)| super::property_text(t, &b));
        // Its driver's own key ("{4d36e972-...}\0007") holds the connection's GUID; a device
        // without a driver has none.
        let guid = text(&DEVPKEY_Device_Driver).and_then(|k| {
            super::reg_string(
                &format!(r"SYSTEM\CurrentControlSet\Control\Class\{k}"),
                "NetCfgInstanceId",
            )
        });
        let class = guid_text(&class);
        out.push(NetDevice {
            instance: icon::until_nul(&buf),
            name: text(&DEVPKEY_Device_FriendlyName)
                .or_else(|| text(&DEVPKEY_Device_DeviceDesc))
                .unwrap_or_default(),
            connection: guid.as_ref().and_then(|guid| {
                super::reg_string(
                    &format!(r"SYSTEM\CurrentControlSet\Control\Network\{class}\{guid}\Connection"),
                    "Name",
                )
            }),
            service: text(&DEVPKEY_Device_Service),
            version: text(&DEVPKEY_Device_DriverVersion),
            date: prop(&DEVPKEY_Device_DriverDate).and_then(|(t, b)| {
                let b: [u8; 8] = b.get(..8)?.try_into().ok()?;
                (t == DEVPROP_TYPE_FILETIME).then(|| u64::from_le_bytes(b))
            }),
            provider: text(&DEVPKEY_Device_DriverProvider),
            maker: text(&DEVPKEY_Device_Manufacturer),
            inf: text(&DEVPKEY_Device_DriverInfPath),
            problem: prop(&DEVPKEY_Device_ProblemCode)
                .and_then(|(t, b)| super::property_u32(t, &b))
                .unwrap_or(0),
            guid: guid.unwrap_or_default(),
        });
    }
    Some(out)
}

/// A string WinHTTP allocated, copied and freed. None when there is none.
fn taken(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let s = text(p);
    // SAFETY: allocated by WinHTTP for its caller to free with GlobalFree; not used after.
    unsafe { GlobalFree(p.cast()) };
    (!s.trim().is_empty()).then_some(s)
}

type CloseFn = unsafe extern "system" fn(HANDLE, *const c_void) -> u32;
type InterfacesFn = unsafe extern "system" fn(
    HANDLE,
    *const c_void,
    *mut *mut wlan::WLAN_INTERFACE_INFO_LIST,
) -> u32;
type QueryFn = unsafe extern "system" fn(
    HANDLE,
    *const GUID,
    wlan::WLAN_INTF_OPCODE,
    *const c_void,
    *mut u32,
    *mut *mut c_void,
    *mut i32,
) -> u32;
type AccessPointsFn = unsafe extern "system" fn(
    HANDLE,
    *const GUID,
    *const wlan::DOT11_SSID,
    wlan::DOT11_BSS_TYPE,
    i32,
    *const c_void,
    *mut *mut wlan::WLAN_BSS_LIST,
) -> u32;
type FreeFn = unsafe extern "system" fn(*const c_void);

/// `wlan_intf_opcode_realtime_connection_quality` (wlanapi.h of the Windows 11 24H2 SDK), which
/// windows-sys doesn't have yet. "It omits location-sensitive information, and for that reason it
/// doesn't require location access privileges" (`WLAN_INTF_OPCODE`'s documentation).
const REALTIME_CONNECTION_QUALITY: wlan::WLAN_INTF_OPCODE = 19;

/// Wi-Fi's functions, from wlanapi.dll.
struct Wlan {
    handle: HANDLE,
    close: CloseFn,
    interfaces: InterfacesFn,
    query: QueryFn,
    access_points: AccessPointsFn,
    free: FreeFn,
}

impl Drop for Wlan {
    fn drop(&mut self) {
        // SAFETY: the handle opened in `open`, closed once.
        unsafe { (self.close)(self.handle, null()) };
    }
}

/// Memory the Wi-Fi service gave, freed when dropped.
struct WlanMemory(*mut c_void, FreeFn);

impl Drop for WlanMemory {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: allocated by wlanapi for its caller, freed once.
            unsafe { (self.1)(self.0) };
        }
    }
}

impl Wlan {
    fn open() -> Result<Wlan, WifiError> {
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        // By its full path, never searched for.
        let dll = OsWin.system_dir().ok_or(WifiError::Missing)? + r"\wlanapi.dll";
        let dll = super::wide(&dll);
        // SAFETY: a NUL-terminated full path; the library stays loaded for the process's life.
        let module = unsafe { LoadLibraryW(dll.as_ptr()) };
        if module.is_null() {
            return Err(WifiError::Missing);
        }
        let find = |name: &CStr| {
            // SAFETY: the module just loaded; the name is NUL-terminated.
            unsafe { GetProcAddress(module, name.as_ptr().cast()) }.ok_or(WifiError::Missing)
        };
        type Any = unsafe extern "system" fn() -> isize;
        type Open = unsafe extern "system" fn(u32, *const c_void, *mut u32, *mut HANDLE) -> u32;
        // SAFETY: WlanOpenHandle has this signature (wlanapi.h).
        let open = unsafe { std::mem::transmute::<Any, Open>(find(c"WlanOpenHandle")?) };
        // SAFETY: each function has the signature its field declares (wlanapi.h).
        let mut w = unsafe {
            Wlan {
                handle: null_mut(),
                close: std::mem::transmute::<Any, CloseFn>(find(c"WlanCloseHandle")?),
                interfaces: std::mem::transmute::<Any, InterfacesFn>(find(c"WlanEnumInterfaces")?),
                query: std::mem::transmute::<Any, QueryFn>(find(c"WlanQueryInterface")?),
                access_points: std::mem::transmute::<Any, AccessPointsFn>(find(
                    c"WlanGetNetworkBssList",
                )?),
                free: std::mem::transmute::<Any, FreeFn>(find(c"WlanFreeMemory")?),
            }
        };
        let (mut version, mut handle) = (0u32, null_mut());
        // SAFETY: version 2 (Vista and later); `handle` receives the session.
        let r = unsafe { open(2, null(), &mut version, &mut handle) };
        if r != 0 {
            // Nothing to close.
            std::mem::forget(w);
            return Err(wifi_error(r));
        }
        w.handle = handle;
        Ok(w)
    }

    /// One of an interface's values, as the bytes Windows gave.
    fn bytes(&self, g: &GUID, what: wlan::WLAN_INTF_OPCODE) -> Option<Vec<u8>> {
        let (mut len, mut p) = (0u32, null_mut());
        // SAFETY: the open session, an interface it listed; `p` receives memory freed below.
        let r = unsafe { (self.query)(self.handle, g, what, null(), &mut len, &mut p, null_mut()) };
        let m = WlanMemory(p, self.free);
        (r == 0 && !p.is_null())
            // SAFETY: Windows gave `len` bytes there.
            .then(|| unsafe { std::slice::from_raw_parts(m.0.cast::<u8>(), len as usize) }.to_vec())
    }

    /// One of an interface's values, as a `T`.
    fn value<T: Copy>(&self, g: &GUID, what: wlan::WLAN_INTF_OPCODE) -> Option<T> {
        let b = self.bytes(g, what)?;
        (b.len() >= std::mem::size_of::<T>())
            // SAFETY: at least a whole `T` of plain data is there.
            .then(|| unsafe { b.as_ptr().cast::<T>().read_unaligned() })
    }

    fn read(&self, ask: bool) -> Result<Vec<Wifi>, WifiError> {
        let mut list = null_mut();
        // SAFETY: the open session; `list` receives memory freed below.
        let r = unsafe { (self.interfaces)(self.handle, null(), &mut list) };
        let _list = WlanMemory(list.cast(), self.free);
        if r != 0 || list.is_null() {
            return Err(wifi_error(r));
        }
        // SAFETY: `dwNumberOfItems` entries follow the header.
        let infos = unsafe {
            std::slice::from_raw_parts(
                std::ptr::addr_of!((*list).InterfaceInfo).cast::<wlan::WLAN_INTERFACE_INFO>(),
                ((*list).dwNumberOfItems as usize).min(MAX),
            )
        };
        Ok(infos.iter().map(|i| self.interface(i, ask)).collect())
    }

    fn interface(&self, i: &wlan::WLAN_INTERFACE_INFO, ask: bool) -> Wifi {
        let g = &i.InterfaceGuid;
        let connected = i.isState == 1;
        // The connection names the network and the access point: from Windows 11 24H2 on that
        // asks the user for the PC's location, so it is never called there (`ask`).
        let connection = (connected && ask)
            .then(|| {
                self.value::<wlan::WLAN_CONNECTION_ATTRIBUTES>(
                    g,
                    wlan::wlan_intf_opcode_current_connection,
                )
            })
            .flatten()
            .map(|c| {
                let (a, s) = (c.wlanAssociationAttributes, c.wlanSecurityAttributes);
                let n = (a.dot11Ssid.uSSIDLength as usize).min(a.dot11Ssid.ucSSID.len());
                WifiConnection {
                    ssid: a.dot11Ssid.ucSSID[..n].to_vec(),
                    bssid: a.dot11Bssid,
                    phy: a.dot11PhyType,
                    quality: a.wlanSignalQuality,
                    receive_kbps: a.ulRxRate,
                    send_kbps: a.ulTxRate,
                    secured: s.bSecurityEnabled != 0,
                    auth: s.dot11AuthAlgorithm,
                    cipher: s.dot11CipherAlgorithm,
                    frequency_khz: self.frequency(g, &a, s.bSecurityEnabled),
                }
            });
        // Windows' own way to tell how good the connection is without the location. An older
        // Windows doesn't know it, and answers with an error.
        let quality = (connected && !ask)
            .then(|| self.bytes(g, REALTIME_CONNECTION_QUALITY))
            .flatten()
            .and_then(|b| quality(&b));
        let number = |what| connected.then(|| self.value::<u32>(g, what)).flatten();
        Wifi {
            guid: guid_text(g),
            state: i.isState,
            channel: number(wlan::wlan_intf_opcode_channel_number).filter(|&n| n > 0),
            rssi: number(wlan::wlan_intf_opcode_rssi)
                .map(|n| n as i32)
                .filter(|n| (-150..0).contains(n)),
            connection,
            quality,
        }
    }

    /// The connected access point's frequency, from the list Windows already has: no scan.
    fn frequency(
        &self,
        g: &GUID,
        a: &wlan::WLAN_ASSOCIATION_ATTRIBUTES,
        secured: i32,
    ) -> Option<u32> {
        let mut list = null_mut();
        // SAFETY: the open session, an interface it listed, the network's name; `list` receives
        // memory freed below.
        let r = unsafe {
            (self.access_points)(
                self.handle,
                g,
                &a.dot11Ssid,
                a.dot11BssType,
                secured,
                null(),
                &mut list,
            )
        };
        let _list = WlanMemory(list.cast(), self.free);
        if r != 0 || list.is_null() {
            return None;
        }
        // SAFETY: `dwNumberOfItems` entries follow the header.
        let n = unsafe { (*list).dwNumberOfItems } as usize;
        // SAFETY: as above.
        let first =
            unsafe { std::ptr::addr_of!((*list).wlanBssEntries) }.cast::<wlan::WLAN_BSS_ENTRY>();
        (0..n.min(MAX)).find_map(|k| {
            // SAFETY: entry `k` of the `n` there; its fields are read one by one, so a flag byte
            // of any value is never taken for a `bool`.
            unsafe {
                let e = first.add(k);
                let id = std::ptr::addr_of!((*e).dot11Bssid).read_unaligned();
                (id == a.dot11Bssid)
                    .then(|| std::ptr::addr_of!((*e).ulChCenterFrequency).read_unaligned())
            }
        })
    }
}

fn wifi_error(r: u32) -> WifiError {
    use windows_sys::Win32::Foundation::ERROR_SERVICE_NOT_ACTIVE;
    match r {
        ERROR_SERVICE_NOT_ACTIVE => WifiError::Stopped,
        n => WifiError::Failed(n),
    }
}

/// The Network page's questions, answered by this PC's Windows.
#[derive(Default)]
pub struct NetWin {
    /// The Wi-Fi service's session, kept while it answers.
    wlan: Option<Wlan>,
    build: std::cell::OnceCell<u32>,
}

impl NetSystem for NetWin {
    fn build(&self) -> u32 {
        *self.build.get_or_init(super::build_number)
    }

    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64)
    }

    fn local(&self, unix: i64) -> Option<Stamp> {
        OsWin.local(unix)
    }

    fn host_name(&self) -> Option<String> {
        use windows_sys::Win32::System::SystemInformation::ComputerNameDnsHostname;
        super::computer_name(ComputerNameDnsHostname)
    }

    fn primary_suffix(&self) -> Option<String> {
        use windows_sys::Win32::System::SystemInformation::ComputerNameDnsDomain;
        super::computer_name(ComputerNameDnsDomain)
    }

    fn params(&self) -> Option<Params> {
        params()
    }

    fn adapters(&self) -> Option<Vec<Adapter>> {
        adapters()
    }

    fn interfaces(&self) -> Option<Vec<Interface>> {
        interfaces()
    }

    fn routes(&self) -> Option<Vec<Route>> {
        routes()
    }

    fn neighbours(&self) -> Option<Vec<Neighbour>> {
        neighbours()
    }

    fn wifi(&mut self, ask: bool) -> Result<Vec<Wifi>, WifiError> {
        if self.wlan.is_none() {
            self.wlan = Some(Wlan::open()?);
        }
        let got = self.wlan.as_ref().map_or(Ok(Vec::new()), |w| w.read(ask));
        if got.is_err() {
            // The service may have stopped: a new session next time.
            self.wlan = None;
        }
        got
    }

    fn profiles(&self) -> Option<Vec<Profile>> {
        profiles()
    }

    fn devices(&self) -> Option<Vec<NetDevice>> {
        devices()
    }

    fn service_proxy(&self) -> Option<Proxy> {
        use windows_sys::Win32::Networking::WinHttp::{
            WINHTTP_PROXY_INFO, WinHttpGetDefaultProxyConfiguration,
        };
        let mut p = WINHTTP_PROXY_INFO::default();
        // SAFETY: `p` receives the settings; its strings are freed by `taken`.
        let ok = unsafe { WinHttpGetDefaultProxyConfiguration(&mut p) } != 0;
        ok.then(|| Proxy {
            server: taken(p.lpszProxy),
            bypass: taken(p.lpszProxyBypass),
            ..Proxy::default()
        })
    }

    fn user_proxy(&self) -> Option<Proxy> {
        use windows_sys::Win32::Networking::WinHttp::{
            WINHTTP_CURRENT_USER_IE_PROXY_CONFIG, WinHttpGetIEProxyConfigForCurrentUser,
        };
        let mut p = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
        // SAFETY: `p` receives the settings; its strings are freed by `taken`.
        let ok = unsafe { WinHttpGetIEProxyConfigForCurrentUser(&mut p) } != 0;
        ok.then(|| Proxy {
            detect: p.fAutoDetect != 0,
            script: taken(p.lpszAutoConfigUrl),
            server: taken(p.lpszProxy),
            bypass: taken(p.lpszProxyBypass),
        })
    }

    fn firewall(&self) -> Vec<Firewall> {
        mcl_sysinfo::os_more::firewall(&OsWin)
    }

    fn firewall_service(&self) -> Option<bool> {
        OsWin.service_running("mpssvc")
    }

    fn reg(&self, key: &str, value: &str) -> Option<RegValue> {
        super::reg_any(key, value)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use mcl_sysinfo::copy;
    use mcl_sysinfo::network::Reader;
    use mcl_sysinfo::network_page::page;
    use mcl_sysinfo::summary::Got;

    use super::*;

    /// A made-up socket address of each family is read, and a cut or unknown one is none.
    #[test]
    fn socket_addresses_are_read_by_their_family() {
        let mut four = SOCKADDR_IN {
            sin_family: AF_INET,
            ..Default::default()
        };
        four.sin_addr.S_un.S_addr = u32::from_ne_bytes([192, 0, 2, 1]);
        let size = std::mem::size_of::<SOCKADDR_IN>();
        let p: *const SOCKADDR_IN = &four;
        assert_eq!(address(p.cast(), size), "192.0.2.1".parse().ok());
        assert_eq!(address(p.cast(), size - 1), None);
        assert_eq!(address(null(), size), None);

        let want: Ipv6Addr = "2001:db8::1".parse().unwrap();
        let mut six = SOCKADDR_IN6 {
            sin6_family: AF_INET6,
            ..Default::default()
        };
        six.sin6_addr.u.Byte = want.octets();
        let size = std::mem::size_of::<SOCKADDR_IN6>();
        let p: *const SOCKADDR_IN6 = &six;
        assert_eq!(address(p.cast(), size), Some(IpAddr::V6(want)));
        assert_eq!(address(p.cast(), size - 1), None);
        six.sin6_family = 99;
        let p: *const SOCKADDR_IN6 = &six;
        assert_eq!(address(p.cast(), size), None);
    }

    #[test]
    fn a_guid_reads_as_the_registry_writes_it() {
        let g = GUID::from_u128(0x4d36e972_e325_11ce_bfc1_08002be10318);
        assert_eq!(guid_text(&g), "{4D36E972-E325-11CE-BFC1-08002BE10318}");
    }

    /// A connection that goes away while the list is read loses its own entry, not the rest.
    #[test]
    fn a_vanished_connection_leaves_the_other_networks() {
        let mut names = ["one", "gone", "two"].into_iter();
        let got = each(
            || names.next(),
            |n| {
                if n == "gone" {
                    return Err("element not found");
                }
                Ok(Profile {
                    name: n.into(),
                    ..Profile::default()
                })
            },
        );
        let got: Vec<&str> = got.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(got, ["one", "two"]);
    }

    /// Every source answers on whatever Windows runs this, and the page builds from it.
    #[test]
    fn this_pcs_network_is_read() {
        let mut r = Reader::new(NetWin::default());
        r.sample(Duration::ZERO);
        let s = r.sample(Duration::from_secs(1));
        assert!(s.adapters.is_some(), "adapters");
        assert!(s.interfaces.is_some(), "interfaces");
        assert!(s.routes.is_some(), "routes");
        assert!(s.neighbours.is_some(), "neighbours");
        assert!(s.slow.params.is_some(), "the PC's settings");
        assert!(s.slow.devices.is_some(), "devices");
        assert!(s.slow.host_name.is_some(), "the host name");
        assert!(!s.rates.is_empty(), "rates");
        let p = page(Got::Read(&s), None);
        assert!(p.sections.len() >= 5);
    }

    /// The addresses in a line of `ipconfig`'s: IP addresses, and hardware addresses and
    /// identifiers written as pairs of digits.
    fn addresses(line: &str) -> Vec<String> {
        line.split_whitespace()
            .map(|w| w.split(['(', '%']).next().unwrap_or(""))
            .filter(|w| {
                w.parse::<IpAddr>().is_ok()
                    || (w.len() >= 17
                        && w.split('-')
                            .all(|b| b.len() == 2 && u8::from_str_radix(b, 16).is_ok()))
            })
            .map(str::to_string)
            .collect()
    }

    /// Every address `ipconfig /all` shows on this PC is on the page, and every field has its
    /// row. It prints counts and field names, never a value.
    #[test]
    #[ignore = "compares the page with this PC's own ipconfig: run by hand, --nocapture"]
    fn the_page_has_everything_ipconfig_shows() {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // `ipconfig`'s English field names, and the page's.
        const FIELDS: &[(&str, &str)] = &[
            ("Host Name", "Host name"),
            ("Primary Dns Suffix", "Primary DNS suffix"),
            ("Node Type", "Node type"),
            ("IP Routing Enabled", "IP routing"),
            ("WINS Proxy Enabled", "WINS proxy"),
            ("DNS Suffix Search List", "DNS suffix search list"),
            ("Media State", "Media"),
            ("Connection-specific DNS Suffix", "DNS suffix"),
            (
                "Connection-specific DNS Suffix Search List",
                "DNS suffixes searched",
            ),
            ("Description", ""),
            ("Physical Address", "MAC address"),
            ("DHCP Enabled", "DHCP"),
            ("DHCP Class ID", "DHCP class ID"),
            ("Autoconfiguration Enabled", "Automatic IPv4 address"),
            ("IPv6 Address", "IPv6 global address"),
            ("Temporary IPv6 Address", "IPv6 temporary address"),
            ("Link-local IPv6 Address", "IPv6 link-local address"),
            ("IPv4 Address", "IPv4 address"),
            ("Autoconfiguration IPv4 Address", "IPv4 address"),
            ("Subnet Mask", "IPv4 address"),
            ("Lease Obtained", "DHCP lease from"),
            ("Lease Expires", "DHCP lease until"),
            ("Default Gateway", "IPv4 gateway"),
            ("DHCP Server", "DHCP server"),
            ("DHCPv6 IAID", "DHCPv6 IAID"),
            ("DHCPv6 Client DUID", "DHCPv6 client DUID"),
            ("DNS Servers", "DNS servers"),
            ("Primary WINS Server", "WINS servers"),
            ("Secondary WINS Server", "WINS servers"),
            ("NetBIOS over Tcpip", "NetBIOS over TCP/IP"),
        ];
        let out = std::process::Command::new(OsWin.system_dir().unwrap() + r"\ipconfig.exe")
            .arg("/all")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .expect("ipconfig runs");
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        let s = Reader::new(NetWin::default()).sample(Duration::ZERO);
        let shown = copy::page_text(&page(Got::Read(&s), None), false);

        let all: Vec<String> = said.lines().flat_map(addresses).collect();
        let lost = all.iter().filter(|a| !shown.contains(a.as_str())).count();
        println!(
            "addresses and identifiers: {}, not on the page: {lost}",
            all.len()
        );

        let (mut fields, mut missing) = (0, Vec::new());
        for line in said.lines().filter(|l| l.starts_with("   ")) {
            let Some((label, _)) = line.split_once(" :") else {
                continue;
            };
            let label = label.trim_matches([' ', '.']);
            fields += 1;
            let row = FIELDS.iter().find(|(theirs, _)| *theirs == label);
            match row {
                Some((_, ours)) if shown.contains(&format!("{ours}: ")) || ours.is_empty() => {}
                _ => missing.push(label.to_string()),
            }
        }
        missing.sort();
        missing.dedup();
        println!("fields: {fields}, with no row: {missing:?}");
        assert!(!all.is_empty() && lost == 0 && missing.is_empty());
    }
}
