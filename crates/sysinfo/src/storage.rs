//! The Storage category (#77): each drive with its health, temperature and partitions, and each
//! volume with its space, read while the page is on screen.
//!
//! # Fields, where each comes from, and the first Windows that gives it
//!
//! Everything reads without a driver and, unless a line says so, without administrator rights:
//! the drives are opened with no access asked for, and only control codes any program may send
//! are sent ([`Ask`]; a test holds them to that).
//!
//! | Field | Source | Windows |
//! |---|---|---|
//! | Which drives there are, their icon | SetupAPI, `GUID_DEVINTERFACE_DISK` | 7 |
//! | Controller, its PCI Express link | the parent device's properties; `DEVPKEY_PciDevice_*LinkSpeed/Width` | 7; 8 |
//! | Number ("Drive 0") | `IOCTL_STORAGE_GET_DEVICE_NUMBER` | 7 |
//! | Asleep or awake | `GetDevicePowerState` | 7 |
//! | Model, firmware, serial, bus, removable | `StorageDeviceProperty` (the class driver's copy) | 7 |
//! | Card or disk in a reader | `IOCTL_STORAGE_CHECK_VERIFY2` | 7 |
//! | Capacity, sectors | `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX`, `StorageAccessAlignmentProperty` | 7 |
//! | Hard disk or solid state | `StorageDeviceSeekPenaltyProperty` | 7 |
//! | TRIM | `StorageDeviceTrimProperty` | 7 |
//! | Rotation rate, form factor, SATA speed | the drive's ATA identity, `StorageDeviceProtocolSpecificProperty` | 10 |
//! | NVMe version, limits, real serial | the NVMe controller's identity, the same property | 10 |
//! | NVMe health log | log page 2, the same property | 10 |
//! | SMART: the drive's own forecast, attributes | `IOCTL_STORAGE_PREDICT_FAILURE` | 7 |
//! | Temperature | `StorageDeviceTemperatureProperty`; else the health log or SMART, once | 10; 7 |
//! | Reading, writing, busy, queue | `\PhysicalDisk(*)` performance counters | 7 |
//! | Partition style, partitions | `IOCTL_DISK_GET_DRIVE_LAYOUT_EX` | 7 |
//! | Volumes, letters, mount folders | `FindFirstVolumeW`, `GetVolumePathNamesForVolumeNameW` | 7 |
//! | Which drives a volume is on | `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` | 7 |
//! | In use (mounted) | `NtQueryVolumeInformationFile`, `FileFsDeviceInformation` | 7 |
//! | Label, serial, file system | `GetVolumeInformationW` | 7 |
//! | Size, used, free, cluster size | `GetDiskFreeSpaceExW`, `GetDiskFreeSpaceW` | 7 |
//! | Needs a check (dirty) | `FSCTL_IS_VOLUME_DIRTY`, administrator only | 7 |
//! | BitLocker | `Win32_EncryptableVolume`, administrator only | 7 |
//! | Storage Spaces | `MSFT_StoragePool`, `MSFT_PhysicalDisk`, only when a drive is one of theirs | 8 |
//!
//! # Hands off
//!
//! Nothing here writes, tests or wakes a drive:
//! - A drive Windows has put to sleep is asked only for what its driver remembers. A spinning
//!   drive's temperature is read again only once it has worked since the last reading, so the
//!   page never keeps one from going to sleep. (A drive that spun down on its own, without
//!   telling Windows, can't be told from an awake one without administrator rights.)
//! - A volume Windows hasn't opened (a recovery partition, an empty reader) stays that way:
//!   asking for its label would make Windows mount it, which may write to it, or show the
//!   "No Disk" box.
//!
//! # A drive that hangs
//!
//! Each drive and each volume is asked on a thread of its own ([`StorageProbe::spawn`]). One
//! that doesn't answer within [`LIMIT`] says so; the others go on, and it is never asked twice at
//! once.
