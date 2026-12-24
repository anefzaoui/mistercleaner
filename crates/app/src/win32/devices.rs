//! The devices Windows says are present, and the desktop's screens (#77; mcl-sysinfo's
//! devices.rs): what Windows has already, from SetupAPI's records, the registry and the desktop's
//! own settings. No device is opened, so none is asked anything.
//!
//! user32's two functions for the screens are in Windows since 2000; they are looked up at run
//! time, as the list of functions the app may import is a short one.

use std::ffi::CStr;

use mcl_sysinfo::cpu::RegValue;
use mcl_sysinfo::devices::{self, Device, DeviceSystem, Mode, Screen};
use mcl_sysinfo::os::View;
use mcl_sysinfo::pci;
use windows_sys::Win32::Foundation::DEVPROPKEY;

use super::{device_property, icon, property_list, property_text, property_u32, wide};

pub struct DevicesWin;

impl DeviceSystem for DevicesWin {
    fn devices(&self) -> Option<Vec<Device>> {
        list(None, devices::MOST + 1)
    }

    fn screens(&self) -> Option<Vec<Screen>> {
        screens()
    }

    fn reg(&self, view: View, key: &str, value: &str) -> Option<RegValue> {
        super::reg_in(view, key, value)
    }

    fn subkeys(&self, view: View, key: &str) -> Option<Vec<String>> {
        use windows_sys::Win32::System::Registry::KEY_ENUMERATE_SUB_KEYS;
        super::reg_open(view, key, KEY_ENUMERATE_SUB_KEYS)?;
        Some(super::reg_names(view, key, false))
    }
}

/// Every device that is present, as SetupAPI describes it, or those one enumerator found
/// ("PCI"); `most` at most. The PCI Express link's properties exist from Windows 8 on: Windows 7
/// leaves them out.
pub(super) fn list(enumerator: Option<&str>, most: usize) -> Option<Vec<Device>> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DIGCF_ALLCLASSES, DIGCF_PRESENT, SP_DEVINFO_DATA, SetupDiEnumDeviceInfo,
        SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW,
    };
    use windows_sys::Win32::Devices::Properties::{
        DEVPKEY_Device_Address, DEVPKEY_Device_BusNumber, DEVPKEY_Device_Class,
        DEVPKEY_Device_CompatibleIds, DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_DriverDate,
        DEVPKEY_Device_DriverProvider, DEVPKEY_Device_DriverVersion, DEVPKEY_Device_FriendlyName,
        DEVPKEY_Device_HardwareIds, DEVPKEY_Device_Manufacturer, DEVPKEY_Device_Parent,
        DEVPKEY_Device_ProblemCode, DEVPKEY_Device_Service,
    };
    // DEVPKEY_PciDevice_*: the device's kind (1), the link's speed and width now (9, 10) and at
    // most (11, 12).
    let pci = |pid: u32| DEVPROPKEY {
        fmtid: windows_sys::core::GUID::from_u128(0x3ab22e31_8264_4b4e_9af5_a8d2d8e33e62),
        pid,
    };
    let enumerator = enumerator.map(wide);
    // SAFETY: every class's present devices, of one enumerator when it is named (NUL-terminated,
    // outlives the call); no window.
    let list = icon::dev_list(unsafe {
        SetupDiGetClassDevsW(
            std::ptr::null(),
            enumerator.as_ref().map_or(std::ptr::null(), |e| e.as_ptr()),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_ALLCLASSES,
        )
    })?;
    let mut out = Vec::new();
    for i in 0..most as u32 {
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
            SetupDiGetDeviceInstanceIdW(
                list.0,
                &d,
                buf.as_mut_ptr(),
                buf.len() as u32,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            continue;
        }
        let prop = |key: &DEVPROPKEY| device_property(list.0, &d, key);
        let text = |key: &DEVPROPKEY| prop(key).and_then(|(t, b)| property_text(t, &b));
        let texts = |key: &DEVPROPKEY| {
            prop(key)
                .map(|(t, b)| property_list(t, &b))
                .unwrap_or_default()
        };
        let number = |key: &DEVPROPKEY| prop(key).and_then(|(t, b)| property_u32(t, &b));
        let pair = |a: u32, b: u32| Some((number(&pci(a))?, number(&pci(b))?));
        let base = pci::Device {
            instance: icon::until_nul(&buf),
            name: text(&DEVPKEY_Device_FriendlyName)
                .or_else(|| text(&DEVPKEY_Device_DeviceDesc))
                .unwrap_or_default(),
            hardware_ids: texts(&DEVPKEY_Device_HardwareIds),
            compatible_ids: texts(&DEVPKEY_Device_CompatibleIds),
            bus: number(&DEVPKEY_Device_BusNumber),
            address: number(&DEVPKEY_Device_Address),
            service: text(&DEVPKEY_Device_Service),
            driver_version: text(&DEVPKEY_Device_DriverVersion),
            maker: text(&DEVPKEY_Device_Manufacturer),
            class_name: text(&DEVPKEY_Device_Class),
            kind: number(&pci(1)),
            link: pair(9, 10),
            link_max: pair(11, 12),
            problem: number(&DEVPKEY_Device_ProblemCode),
        };
        out.push(Device {
            base,
            class: guid_text(&d.ClassGuid),
            driver_day: prop(&DEVPKEY_Device_DriverDate)
                .and_then(|(t, b)| property_filetime(t, &b))
                .and_then(devices::day_of),
            driver_from: text(&DEVPKEY_Device_DriverProvider),
            parent: text(&DEVPKEY_Device_Parent),
        });
    }
    Some(out)
}

/// "4d36e968-e325-11ce-bfc1-08002be10318", as `devices::class` writes the classes.
fn guid_text(g: &windows_sys::core::GUID) -> String {
    let d = g.data4;
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1, g.data2, g.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
    )
}

/// A device property that is a time.
fn property_filetime(kind: u32, b: &[u8]) -> Option<u64> {
    use windows_sys::Win32::Devices::Properties::DEVPROP_TYPE_FILETIME;
    let bytes = b.get(..8)?.try_into().ok()?;
    (kind == DEVPROP_TYPE_FILETIME).then(|| u64::from_le_bytes(bytes))
}

/// The desktop's screens, each with its monitor and the mode it is in now.
fn screens() -> Option<Vec<Screen>> {
    use windows_sys::Win32::Graphics::Gdi::{
        DEVMODEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICE_PRIMARY_DEVICE,
        DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::UI::WindowsAndMessaging::EDD_GET_DEVICE_INTERFACE_NAME;
    type Any = unsafe extern "system" fn() -> isize;
    type Devices = unsafe extern "system" fn(*const u16, u32, *mut DISPLAY_DEVICEW, u32) -> i32;
    type Settings = unsafe extern "system" fn(*const u16, u32, *mut DEVMODEW, u32) -> i32;
    /// More screens than a desktop can have.
    const MOST: u32 = 128;

    let user32 = wide("user32.dll");
    // SAFETY: a NUL-terminated name of a library the app has loaded for its window.
    let user32 = unsafe { GetModuleHandleW(user32.as_ptr()) };
    if user32.is_null() {
        return None;
    }
    // SAFETY: a loaded module and a NUL-terminated name.
    let find = |name: &CStr| unsafe { GetProcAddress(user32, name.as_ptr().cast()) };
    let (Some(devices), Some(settings)) = (
        find(c"EnumDisplayDevicesW"),
        find(c"EnumDisplaySettingsExW"),
    ) else {
        return None;
    };
    // SAFETY: both functions have these signatures (winuser.h).
    let (devices, settings) = unsafe {
        (
            std::mem::transmute::<Any, Devices>(devices),
            std::mem::transmute::<Any, Settings>(settings),
        )
    };
    let device = |of: *const u16, n: u32, flags: u32| {
        let mut d = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // SAFETY: `of` is null or a NUL-terminated name; `d` has its size set.
        (unsafe { devices(of, n, &mut d, flags) } != 0).then_some(d)
    };
    let mut out = Vec::new();
    for n in 0..MOST {
        let Some(on) = device(std::ptr::null(), n, 0) else {
            break;
        };
        if on.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP == 0 {
            continue;
        }
        let mut mode = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let name = on.DeviceName.as_ptr();
        // SAFETY: the display's NUL-terminated name; `mode` has its size set, and no driver's
        // extra bytes are asked for.
        let read = unsafe { settings(name, ENUM_CURRENT_SETTINGS, &mut mode, 0) } != 0;
        // SAFETY: for a display the union holds its place on the desktop; plain numbers, zero when
        // nothing was read.
        let at = unsafe { mode.Anonymous1.Anonymous2.dmPosition };
        let screen = Screen {
            monitor: None,
            adapter: icon::until_nul(&on.DeviceString),
            mode: read.then(|| Mode {
                width: mode.dmPelsWidth,
                height: mode.dmPelsHeight,
                hertz: Some(mode.dmDisplayFrequency).filter(|hz| *hz > 1),
                bits: mode.dmBitsPerPel,
                at: (at.x, at.y),
            }),
            primary: on.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE != 0,
        };
        // Two monitors that show the same picture are two members of one display.
        let monitors: Vec<String> = (0..MOST)
            .map_while(|m| device(name, m, EDD_GET_DEVICE_INTERFACE_NAME))
            .filter(|m| m.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP != 0)
            .filter_map(|m| devices::instance_of(&icon::until_nul(&m.DeviceID)))
            .collect();
        if monitors.is_empty() {
            out.push(screen);
            continue;
        }
        out.extend(monitors.into_iter().map(|m| Screen {
            monitor: Some(m),
            ..screen.clone()
        }));
    }
    // A desktop has a screen: none at all is no answer.
    (!out.is_empty()).then_some(out)
}
