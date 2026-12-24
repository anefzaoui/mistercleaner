//! What System Info's Storage page asks Windows (#77; mcl-sysinfo's storage.rs, whose field list
//! says where each value comes from). Only reads. Drives and volumes are opened with no access at
//! all, which any program may do and which never makes Windows mount a volume; only the "needs a
//! check" mark, an administrator's to read, opens a volume Windows has open already for reading.
//!
//! Every function here is in a DLL and export Windows 7 SP1 has. The control codes and
//! properties newer Windows added are data: an older one answers "invalid function", and the
//! page says so.

use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};

use mcl_sysinfo::os::{self, OsSystem};
use mcl_sysinfo::storage::{
    Activity, Answered, Ask, Asking, DiskDevice, Space, StorageProbe, VolumeDevice, VolumeInfo, Why,
};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation as setup;
use windows_sys::Win32::Foundation::{
    CloseHandle, DEVPROPKEY, ERROR_MORE_DATA, ERROR_NO_MORE_FILES, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE, RtlNtStatusToDosError,
};
use windows_sys::Win32::Storage::FileSystem as fs;
use windows_sys::Win32::System::IO::DeviceIoControl;

use super::{OsWin, device_property, icon, property_text, property_u32, wide};

/// winioctl.h's `GUID_DEVINTERFACE_DISK`, the interface every drive has.
const GUID_DEVINTERFACE_DISK: windows_sys::core::GUID =
    windows_sys::core::GUID::from_u128(0x53f56307_b6bf_11d0_94f2_00a0c91efb8b);

/// winioctl.h's `FSCTL_IS_VOLUME_DIRTY`.
const FSCTL_IS_VOLUME_DIRTY: u32 = 0x9_0078;

/// The most drives and volumes listed.
const MAX: usize = 256;

fn last() -> u32 {
    // SAFETY: a plain call, right after the one that failed.
    unsafe { GetLastError() }
}

/// A drive or volume, closed when dropped.
struct Open(HANDLE);

impl Open {
    /// `access` 0 opens the device itself, without mounting anything or reading its media.
    fn new(path: &str, access: u32) -> Result<Open, u32> {
        let w = wide(path);
        // SAFETY: `w` is NUL-terminated; an existing device, shared with everyone.
        let h = unsafe {
            fs::CreateFileW(
                w.as_ptr(),
                access,
                fs::FILE_SHARE_READ | fs::FILE_SHARE_WRITE | fs::FILE_SHARE_DELETE,
                null(),
                fs::OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            Err(last())
        } else {
            Ok(Open(h))
        }
    }

    /// Sends a control code and gives its answer, `room` bytes at most.
    fn control(&self, code: u32, input: &[u8], room: usize) -> Result<Vec<u8>, u32> {
        // Eight-byte units, for the structures' alignment.
        let mut out = vec![0u64; room.div_ceil(8).max(1)];
        let mut got = 0u32;
        let size = (out.len() * 8) as u32;
        // SAFETY: both buffers have the sizes given; the handle is synchronous.
        let ok = unsafe {
            DeviceIoControl(
                self.0,
                code,
                input.as_ptr().cast(),
                input.len() as u32,
                out.as_mut_ptr().cast(),
                size,
                &mut got,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(last());
        }
        let mut b: Vec<u8> = out.iter().flat_map(|n| n.to_ne_bytes()).collect();
        b.truncate(got as usize);
        Ok(b)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: the handle opened in `new`, closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// `DEVPKEY_PciDevice_CurrentLinkSpeed` (9) and the ones after it: width, and the most of each.
fn pci(pid: u32) -> DEVPROPKEY {
    DEVPROPKEY {
        fmtid: windows_sys::core::GUID::from_u128(0x3ab22e31_8264_4b4e_9af5_a8d2d8e33e62),
        pid,
    }
}

fn empty_device() -> setup::SP_DEVINFO_DATA {
    setup::SP_DEVINFO_DATA {
        cbSize: std::mem::size_of::<setup::SP_DEVINFO_DATA>() as u32,
        ..Default::default()
    }
}

/// The most devices between a drive and the top of the tree.
const MAX_DEPTH: usize = 32;

/// Adds what `instance` (a drive's parent) is to `out`, and all it hangs on, up to the top of
/// the device tree. From what Windows keeps of its devices: none is opened.
fn controller(instance: String, out: &mut DiskDevice) {
    use windows_sys::Win32::Devices::Properties::{
        DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_FriendlyName, DEVPKEY_Device_Parent,
    };
    // SAFETY: an empty set of no class, with no window.
    let Some(list) =
        icon::dev_list(unsafe { setup::SetupDiCreateDeviceInfoList(null(), null_mut()) })
    else {
        return;
    };
    let mut next = Some(instance.clone());
    while let Some(at) = next.take().filter(|_| out.ancestors.len() < MAX_DEPTH) {
        let id = wide(&at);
        out.ancestors.push(at);
        let mut d = empty_device();
        // SAFETY: id is NUL-terminated; d's size is set.
        if unsafe { setup::SetupDiOpenDeviceInfoW(list.0, id.as_ptr(), null_mut(), 0, &mut d) } == 0
        {
            break;
        }
        let prop = |key: &DEVPROPKEY| device_property(list.0, &d, key);
        let text = |key: &DEVPROPKEY| prop(key).and_then(|(t, b)| property_text(t, &b));
        next = text(&DEVPKEY_Device_Parent);
        if out.ancestors.len() > 1 {
            continue;
        }
        let number = |pid: u32| prop(&pci(pid)).and_then(|(t, b)| property_u32(t, &b));
        out.controller =
            text(&DEVPKEY_Device_FriendlyName).or_else(|| text(&DEVPKEY_Device_DeviceDesc));
        out.link = number(9).zip(number(10));
        out.link_max = number(11).zip(number(12));
        out.controller_instance = Some(instance.clone());
    }
}

/// Every drive that is present, as SetupAPI lists the disk interface.
fn disks() -> Option<Vec<DiskDevice>> {
    use windows_sys::Win32::Devices::Properties::{
        DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_FriendlyName,
        DEVPKEY_Device_InLocalMachineContainer, DEVPKEY_Device_InstanceId, DEVPKEY_Device_Parent,
    };
    // SAFETY: the interface's present devices, no enumerator, no window.
    let list = icon::dev_list(unsafe {
        setup::SetupDiGetClassDevsW(
            &GUID_DEVINTERFACE_DISK,
            null(),
            null_mut(),
            setup::DIGCF_PRESENT | setup::DIGCF_DEVICEINTERFACE,
        )
    })?;
    let mut out = Vec::new();
    for n in 0..MAX as u32 {
        let mut i = setup::SP_DEVICE_INTERFACE_DATA {
            cbSize: std::mem::size_of::<setup::SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: i's size is set; the call fails past the last member.
        let ok = unsafe {
            setup::SetupDiEnumDeviceInterfaces(list.0, null(), &GUID_DEVINTERFACE_DISK, n, &mut i)
        };
        if ok == 0 {
            break;
        }
        // The path follows the structure's size field, in one buffer aligned for it.
        const ROOM: usize = 2048;
        let mut buf = [0u64; ROOM / 8];
        let detail = buf
            .as_mut_ptr()
            .cast::<setup::SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
        let mut d = empty_device();
        // SAFETY: the buffer is larger than the structure, whose size field alone is set; the
        // call writes ROOM bytes at most.
        let ok = unsafe {
            (*detail).cbSize =
                std::mem::size_of::<setup::SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            setup::SetupDiGetDeviceInterfaceDetailW(
                list.0,
                &i,
                detail,
                ROOM as u32,
                null_mut(),
                &mut d,
            )
        };
        if ok == 0 {
            continue;
        }
        let at = std::mem::offset_of!(setup::SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
        let units: Vec<u16> = buf
            .iter()
            .flat_map(|n| n.to_ne_bytes())
            .collect::<Vec<u8>>()[at..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&p| u16::from_ne_bytes(p))
            .collect();
        let text = |key: &DEVPROPKEY| {
            device_property(list.0, &d, key).and_then(|(t, b)| property_text(t, &b))
        };
        let mut disk = DiskDevice {
            path: icon::until_nul(&units),
            instance: text(&DEVPKEY_Device_InstanceId).unwrap_or_default(),
            name: text(&DEVPKEY_Device_FriendlyName).or_else(|| text(&DEVPKEY_Device_DeviceDesc)),
            // A DEVPROP_BOOLEAN: one byte, 0xFF for yes.
            internal: device_property(list.0, &d, &DEVPKEY_Device_InLocalMachineContainer)
                .and_then(|(_, b)| match b.as_slice() {
                    [0xFF] => Some(true),
                    [0] => Some(false),
                    _ => None,
                }),
            ..DiskDevice::default()
        };
        if let Some(parent) = text(&DEVPKEY_Device_Parent) {
            controller(parent, &mut disk);
        }
        out.push(disk);
    }
    Some(out)
}

/// Every volume's name, letters or not, media or not.
pub(super) fn volumes() -> Option<Vec<String>> {
    struct Find(HANDLE);
    impl Drop for Find {
        fn drop(&mut self) {
            // SAFETY: the search opened below, closed once.
            unsafe { fs::FindVolumeClose(self.0) };
        }
    }
    let mut buf = [0u16; 64];
    // SAFETY: `buf`'s length in characters is given.
    let h = unsafe { fs::FindFirstVolumeW(buf.as_mut_ptr(), buf.len() as u32) };
    if h == INVALID_HANDLE_VALUE {
        return (last() == ERROR_NO_MORE_FILES).then(Vec::new);
    }
    let find = Find(h);
    let mut out = vec![icon::until_nul(&buf)];
    // SAFETY: as above, on the open search.
    while out.len() < MAX
        && unsafe { fs::FindNextVolumeW(find.0, buf.as_mut_ptr(), buf.len() as u32) } != 0
    {
        out.push(icon::until_nul(&buf));
    }
    Some(out)
}

/// The volume's kind and whether Windows has it open, from what Windows keeps of its device.
fn volume_device(volume: &str) -> Result<VolumeDevice, u32> {
    use windows_sys::Wdk::Storage::FileSystem::{
        FileFsDeviceInformation, NtQueryVolumeInformationFile,
    };
    use windows_sys::Wdk::System::SystemServices::FILE_FS_DEVICE_INFORMATION;
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;
    const FILE_DEVICE_CD_ROM: u32 = 2;
    const FILE_DEVICE_DVD: u32 = 0x33;
    const FILE_REMOVABLE_MEDIA: u32 = 1;
    const FILE_DEVICE_IS_MOUNTED: u32 = 0x20;
    let h = Open::new(volume.trim_end_matches('\\'), 0)?;
    let mut io = IO_STATUS_BLOCK::default();
    let mut d = FILE_FS_DEVICE_INFORMATION::default();
    // SAFETY: `d` has the size given; the handle is open and synchronous.
    let status = unsafe {
        NtQueryVolumeInformationFile(
            h.0,
            &mut io,
            (&raw mut d).cast(),
            std::mem::size_of::<FILE_FS_DEVICE_INFORMATION>() as u32,
            FileFsDeviceInformation,
        )
    };
    if status < 0 {
        // SAFETY: a plain conversion.
        return Err(unsafe { RtlNtStatusToDosError(status) });
    }
    let has = |bit| d.Characteristics & bit != 0;
    Ok(VolumeDevice {
        optical: matches!(d.DeviceType, FILE_DEVICE_CD_ROM | FILE_DEVICE_DVD),
        removable: has(FILE_REMOVABLE_MEDIA),
        mounted: has(FILE_DEVICE_IS_MOUNTED),
    })
}

/// The volume's letters and mount folders.
pub(super) fn mounts(volume: &str) -> Vec<String> {
    let w = wide(volume);
    let mut buf = vec![0u16; 1024];
    for _ in 0..2 {
        let mut need = 0u32;
        // SAFETY: `w` is NUL-terminated; `buf`'s length in characters is given.
        let ok = unsafe {
            fs::GetVolumePathNamesForVolumeNameW(
                w.as_ptr(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut need,
            )
        };
        if ok != 0 {
            return buf
                .split(|&c| c == 0)
                .take_while(|s| !s.is_empty())
                .map(String::from_utf16_lossy)
                .collect();
        }
        if last() != ERROR_MORE_DATA || need as usize <= buf.len() || need > 1 << 20 {
            break;
        }
        buf.resize(need as usize, 0);
    }
    Vec::new()
}

/// The page's questions, answered by this PC.
#[derive(Clone, Default)]
pub struct StorageWin {
    /// Opened when they are first read, on the thread that reads them.
    counters: Arc<Mutex<Option<Counters>>>,
}

impl StorageProbe for StorageWin {
    fn spawn(&self, job: Box<dyn FnOnce() + Send>) {
        let spawned = std::thread::Builder::new()
            .name("sysinfo-storage".into())
            .spawn(move || {
                // A drive with no media fails quietly, never with Windows' "No Disk" box.
                super::quiet_thread_errors();
                if let Err(payload) = crate::caught::catch(job) {
                    tracing::error!(
                        "System Info: reading a drive or volume failed: a panic ({})",
                        crate::caught::text(payload.as_ref())
                    );
                }
            });
        if let Err(e) = spawned {
            // The job is gone, and its answer with it: the page says it couldn't be read.
            tracing::warn!("System Info couldn't start reading a drive or volume: {e}");
        }
    }

    fn log(&self, line: &str) {
        tracing::debug!("System Info asked {line}");
    }

    fn build(&self) -> u32 {
        super::build_number()
    }

    fn elevated(&self) -> bool {
        super::is_elevated().unwrap_or(false)
    }

    fn disks(&self) -> Option<Vec<DiskDevice>> {
        disks()
    }

    fn ask(&self, path: &str, ask: Ask) -> Result<Vec<u8>, u32> {
        Open::new(path, 0)?.control(ask.code(), &ask.input(), ask.room())
    }

    fn awake(&self, path: &str) -> Option<bool> {
        use windows_sys::Win32::System::Power::GetDevicePowerState;
        let h = Open::new(path, 0).ok()?;
        let mut on = 0;
        // SAFETY: an open device; `on` receives the answer.
        (unsafe { GetDevicePowerState(h.0, &mut on) } != 0).then_some(on != 0)
    }

    fn volumes(&self) -> Option<Vec<String>> {
        volumes()
    }

    fn volume_device(&self, volume: &str) -> Result<VolumeDevice, u32> {
        volume_device(volume)
    }

    fn mounts(&self, volume: &str) -> Vec<String> {
        mounts(volume)
    }

    fn volume_info(&self, volume: &str) -> Result<VolumeInfo, u32> {
        let w = wide(volume);
        let (mut label, mut name) = ([0u16; 261], [0u16; 261]);
        let (mut serial, mut flags) = (0u32, 0u32);
        // SAFETY: `w` is NUL-terminated; both buffers have the lengths given.
        let ok = unsafe {
            fs::GetVolumeInformationW(
                w.as_ptr(),
                label.as_mut_ptr(),
                label.len() as u32,
                &mut serial,
                null_mut(),
                &mut flags,
                name.as_mut_ptr(),
                name.len() as u32,
            )
        };
        if ok == 0 {
            return Err(last());
        }
        Ok(VolumeInfo {
            label: icon::until_nul(&label),
            serial,
            file_system: icon::until_nul(&name),
            flags,
        })
    }

    fn space(&self, volume: &str) -> Result<Space, u32> {
        let w = wide(volume);
        let (mut total, mut free) = (0u64, 0u64);
        // SAFETY: `w` is NUL-terminated; the numbers are written.
        if unsafe { fs::GetDiskFreeSpaceExW(w.as_ptr(), null_mut(), &mut total, &mut free) } == 0 {
            return Err(last());
        }
        let (mut sectors, mut bytes, mut a, mut b) = (0u32, 0u32, 0u32, 0u32);
        // SAFETY: as above.
        let ok =
            unsafe { fs::GetDiskFreeSpaceW(w.as_ptr(), &mut sectors, &mut bytes, &mut a, &mut b) }
                != 0;
        Ok(Space {
            total,
            free,
            cluster: ok
                .then(|| sectors.checked_mul(bytes))
                .flatten()
                .filter(|&c| c > 0),
        })
    }

    fn dirty(&self, volume: &str) -> Result<bool, u32> {
        use windows_sys::Win32::Foundation::GENERIC_READ;
        let h = Open::new(volume.trim_end_matches('\\'), GENERIC_READ)?;
        let b = h.control(FSCTL_IS_VOLUME_DIRTY, &[], 4)?;
        // VOLUME_IS_DIRTY.
        Ok(b.first().is_some_and(|f| f & 1 != 0))
    }

    fn bitlocker(&self, asking: Asking) -> Result<Answered, Why> {
        let (namespace, query) = os::BITLOCKER;
        super::wmi::connected(namespace, query, |ask| {
            asking(&|| ask().map(|rows| os::encryption(&rows)))
        })
        .unwrap_or_else(|e| Ok(Err(e)))
    }

    fn windows_root(&self) -> Option<String> {
        OsWin
            .windows_dir()?
            .get(..3)
            .map(str::to_string)
            .filter(|r| r.ends_with(":\\"))
    }

    fn activity(&self) -> Option<Vec<Activity>> {
        let mut c = self.counters.lock().unwrap_or_else(|e| e.into_inner());
        c.get_or_insert_with(Counters::default).sample()
    }
}

/// The drives' work, from the performance counters Task Manager shows.
pub struct Counters {
    /// The query as an integer, as the live reader's; 0 when Windows has no such counters.
    query: isize,
    /// Read and written bytes, idle time, the queue.
    counters: [Option<isize>; 4],
    collected: u32,
}

impl Default for Counters {
    fn default() -> Self {
        use windows_sys::Win32::System::Performance::{PdhAddEnglishCounterW, PdhOpenQueryW};
        let mut q = null_mut();
        // SAFETY: a real-time query (no log file); `q` receives its handle.
        let query = if unsafe { PdhOpenQueryW(null(), 0, &mut q) } == 0 {
            q as isize
        } else {
            0
        };
        let counters = [
            "Disk Read Bytes/sec",
            "Disk Write Bytes/sec",
            "% Idle Time",
            "Current Disk Queue Length",
        ]
        .map(|name| {
            if query == 0 {
                return None;
            }
            let w = wide(&format!(r"\PhysicalDisk(*)\{name}"));
            let mut c = null_mut();
            // SAFETY: the open query, a NUL-terminated path; `c` receives the counter.
            (unsafe { PdhAddEnglishCounterW(query as _, w.as_ptr(), 0, &mut c) } == 0)
                .then_some(c as isize)
        });
        Counters {
            query,
            counters,
            collected: 0,
        }
    }
}

impl Drop for Counters {
    fn drop(&mut self) {
        if self.query != 0 {
            // SAFETY: the query opened in `default`, closed once.
            unsafe { windows_sys::Win32::System::Performance::PdhCloseQuery(self.query as _) };
        }
    }
}

impl Counters {
    /// Each drive's work since the last call; empty on the first (a rate needs two readings),
    /// none when Windows has no such counters.
    pub fn sample(&mut self) -> Option<Vec<Activity>> {
        let [Some(read), Some(written), idle, queue] = self.counters else {
            return None;
        };
        // SAFETY: the open query.
        unsafe { windows_sys::Win32::System::Performance::PdhCollectQueryData(self.query as _) };
        self.collected = self.collected.saturating_add(1);
        if self.collected < 2 {
            return Some(Vec::new());
        }
        let values = |c: Option<isize>| c.and_then(super::pdh_array).unwrap_or_default();
        let (written, idle, queue) = (values(Some(written)), values(idle), values(queue));
        let of = |v: &[(String, f64)], name: &str| {
            v.iter()
                .find(|(n, _)| n == name)
                .map(|x| x.1)
                .filter(|x| x.is_finite())
        };
        let all = values(Some(read));
        Some(
            all.iter()
                // "0 C: D:": the drive's number, then its letters. ("_Total" has none.)
                .filter_map(|(name, read)| {
                    Some(Activity {
                        disk: name.split(' ').next()?.parse().ok()?,
                        read: read.max(0.0),
                        written: of(&written, name).unwrap_or(0.0).max(0.0),
                        busy: of(&idle, name).map(|i| (100.0 - i).clamp(0.0, 100.0)),
                        queue: of(&queue, name).map(|q| q.max(0.0)),
                    })
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcl_sysinfo::storage::{DEVICE, Depth, Distrust, Reader, Snapshot};
    use std::time::Duration;

    /// This PC's drives and volumes answer (read-only questions, no access asked for); nothing
    /// of them is printed when a check fails. Run by hand, on a PC whose drives you can spare:
    /// even a question can make a bad drive or enclosure reset.
    #[test]
    #[ignore = "asks this PC's real drives"]
    fn this_pcs_drives_answer() {
        let mut r = Reader::new(StorageWin::default(), Distrust::default());
        let end = std::time::Instant::now() + Duration::from_secs(30);
        let s: Snapshot = loop {
            let s = r.sample(Duration::ZERO, Depth::Page);
            if !r.waiting(Depth::Page) {
                break s;
            }
            assert!(std::time::Instant::now() < end, "the drives didn't answer");
        };
        let drives = s.drives.expect("a list of drives");
        assert!(!drives.is_empty(), "no drive");
        assert!(drives.iter().all(|d| !d.device.path.is_empty()));
        assert!(drives.iter().all(|d| d.facts.descriptor.is_ok()));
        let volumes = s.volumes.expect("a list of volumes");
        let windows = volumes.iter().find(|v| v.windows);
        let windows = windows.expect("the volume Windows is on");
        assert!(windows.device.mounted);
        assert!(windows.space.is_ok_and(|s| s.total > s.free));
        assert!(windows.extents.as_ref().is_ok_and(|e| !e.is_empty()));
        // One Windows hasn't opened was not opened for this.
        for v in volumes.iter().filter(|v| !v.device.mounted) {
            assert!(v.info.is_err() && v.space.is_err());
        }
    }

    #[test]
    fn a_drive_that_is_not_there_gives_an_error() {
        let win = StorageWin::default();
        let path = r"\\.\PhysicalDrive9999";
        assert_eq!(win.ask(path, DEVICE), Err(2));
        assert_eq!(win.awake(path), None);
        let volume = r"\\?\Volume{00000000-0000-0000-0000-000000000000}\";
        assert!(win.volume_device(volume).is_err());
        assert!(win.mounts(volume).is_empty());
        assert!(win.volume_info(volume).is_err());
        assert!(win.space(volume).is_err());
    }

    /// The threads that touch drives never show Windows' "No Disk" box (#101), and a panic on
    /// one is caught.
    #[test]
    fn its_threads_are_quiet_and_caught() {
        let (tx, rx) = std::sync::mpsc::channel();
        StorageWin::default().spawn(Box::new(move || {
            let _ = tx.send((
                super::super::thread_errors_are_quiet(),
                crate::caught::catching(),
            ));
        }));
        let got = rx.recv_timeout(Duration::from_secs(60));
        assert_eq!(got, Ok((true, true)));
    }

    #[test]
    #[ignore = "reads this PC's drive counters"]
    fn the_counters_name_drives_by_number() {
        let mut c = Counters::default();
        // A Windows without disk counters (they can be turned off) says so.
        let Some(first) = c.sample() else {
            return;
        };
        assert!(first.is_empty());
        std::thread::sleep(Duration::from_millis(100));
        let a = c.sample().expect("a second reading");
        assert!(a.iter().all(|a| a.read.is_finite() && a.written >= 0.0));
    }
}
