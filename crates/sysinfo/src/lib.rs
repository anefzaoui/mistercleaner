//! System Info's facts (#77): what each category shows, as a [`Page`] of sections, rows, chips
//! and tables, and its plain-text copy. The app draws every page with one view (facts.rs); a
//! category only builds its page. The readers ask Windows through small traits the app's
//! win32.rs answers, so they run on fixtures in tests.

pub mod board;
pub mod copy;
pub mod cpu;
pub mod cpuid;
pub mod devices;
pub mod devices_page;
pub mod edid;
pub mod fmt;
pub mod jedec;
pub mod live;
pub mod model;
pub mod network;
pub mod network_page;
pub mod order;
pub mod os;
pub mod os_more;
pub mod pci;
pub mod ram;
pub mod select;
pub mod smbios;
pub mod speak;
pub mod storage;
mod storage_bitlocker;
pub mod storage_decode;
mod storage_guard;
pub mod storage_page;
pub mod summary;
pub mod topology;

pub use model::{Chip, ChipState, Chips, Column, Item, NEEDS_DRIVER, Page, Row, Section, Table};

#[cfg(test)]
mod testdata;

#[cfg(test)]
mod testdata_storage;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_board;

#[cfg(test)]
mod tests_devices;

#[cfg(test)]
mod tests_fuzz;

#[cfg(test)]
mod tests_network;

#[cfg(test)]
mod tests_os;

#[cfg(test)]
mod tests_ram;

#[cfg(test)]
mod tests_storage;

#[cfg(test)]
mod tests_storage_decode;

#[cfg(test)]
mod tests_cpu;

#[cfg(test)]
mod tests_sort;
