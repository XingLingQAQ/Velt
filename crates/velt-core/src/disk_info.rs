//! Pure user-mode, panic-free disk inventory and capability probing.
//!
//! Enumerates physical disks via SetupAPI (`GUID_DEVINTERFACE_DISK`), maps
//! mounted volume drive letters per physical `device_number` via
//! `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`, and queries non-destructive storage
//! descriptors (`access = 0` first with shared read/write). Unsupported,
//! denied, or virtualized fields always remain `None`.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::fmt::Write as _;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_IDW, CM_Get_Parent, CR_SUCCESS, DIGCF_DEVICEINTERFACE,
    DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW,
};
use windows::Win32::Devices::Properties::{
    DEVPROP_TYPE_BYTE, DEVPROP_TYPE_UINT16, DEVPROP_TYPE_UINT32, DEVPROPTYPE,
};
use windows::Win32::Foundation::{
    DEVPROPKEY, ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA, HANDLE, INVALID_HANDLE_VALUE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, FindFirstVolumeW,
    FindNextVolumeW, FindVolumeClose, GetVolumePathNamesForVolumeNameW, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::core::{GUID, PCWSTR};

const GUID_DEVINTERFACE_DISK: GUID = GUID::from_u128(0x53f5_6307_b6bf_11d0_94f2_00a0_c91e_fb8b);

// Well-known WDK pciprop.h keys: {3AB22E31-8264-4B4E-9AF5-A8D2D8E33E62}
const PCI_DEVICE_PROP_GUID: GUID = GUID::from_u128(0x3ab2_2e31_8264_4b4e_9af5_a8d2_d8e3_3e62);
const DEVPKEY_PCI_CURRENT_LINK_SPEED: DEVPROPKEY = DEVPROPKEY {
    fmtid: PCI_DEVICE_PROP_GUID,
    pid: 9,
};
const DEVPKEY_PCI_CURRENT_LINK_WIDTH: DEVPROPKEY = DEVPROPKEY {
    fmtid: PCI_DEVICE_PROP_GUID,
    pid: 10,
};
const DEVPKEY_PCI_MAX_LINK_SPEED: DEVPROPKEY = DEVPROPKEY {
    fmtid: PCI_DEVICE_PROP_GUID,
    pid: 11,
};
const DEVPKEY_PCI_MAX_LINK_WIDTH: DEVPROPKEY = DEVPROPKEY {
    fmtid: PCI_DEVICE_PROP_GUID,
    pid: 12,
};

const IOCTL_DISK_GET_DRIVE_GEOMETRY_EX: u32 = 0x0007_00A0;
const IOCTL_STORAGE_GET_DEVICE_NUMBER: u32 = 0x002D_1080;
const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;

const MAX_DISK_EXTENTS: usize = 4096;
const MAX_VOLUME_PATH_NAMES_UTF16: usize = 65_536;

const FILE_DEVICE_DISK: u32 = 0x0000_0007;

const PROPERTY_STANDARD_QUERY: u32 = 0;
const STORAGE_DEVICE_PROPERTY: u32 = 0;
const STORAGE_DEVICE_WRITE_CACHE_PROPERTY: u32 = 4;
const STORAGE_DEVICE_TRIM_PROPERTY: u32 = 8;
const STORAGE_ADAPTER_PROTOCOL_SPECIFIC_PROP_ID: u32 = 49;
const PROTOCOL_TYPE_NVME: u32 = 3;
const NVME_DATA_TYPE_IDENTIFY: u32 = 1;
const NVME_IDENTIFY_CNS_CONTROLLER: u32 = 1;
const NVME_IDENTIFY_LEN: usize = 4096;

/// Stable per-device-instance identifier within a process lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DiskId(pub u64);

impl DiskId {
    /// Derives a deterministic 64-bit FNV-1a identifier from an instance key.
    pub fn from_instance_id(instance_id: &str) -> Self {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in instance_id.bytes() {
            hash ^= u64::from(b.to_ascii_uppercase());
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        Self(hash)
    }
}

/// Physical or virtual storage bus type reported by Windows `STORAGE_BUS_TYPE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StorageBus {
    Nvme,
    Sata,
    Ata,
    Atapi,
    Sas,
    Scsi,
    Usb,
    Raid,
    Spaces,
    Virtual,
    FileBackedVirtual,
    Other(u32),
}

impl StorageBus {
    pub const fn from_win32(bus_type: u32) -> Self {
        match bus_type {
            1 => Self::Scsi,
            2 => Self::Atapi,
            3 => Self::Ata,
            7 => Self::Usb,
            8 => Self::Raid,
            10 => Self::Sas,
            11 => Self::Sata,
            14 => Self::Virtual,
            15 => Self::FileBackedVirtual,
            16 => Self::Spaces,
            17 => Self::Nvme,
            other => Self::Other(other),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Nvme => "NVMe",
            Self::Sata => "SATA",
            Self::Ata => "ATA",
            Self::Atapi => "ATAPI",
            Self::Sas => "SAS",
            Self::Scsi => "SCSI",
            Self::Usb => "USB",
            Self::Raid => "RAID",
            Self::Spaces => "Storage Spaces",
            Self::Virtual => "Virtual",
            Self::FileBackedVirtual => "Virtual (File)",
            Self::Other(_) => "—",
        }
    }
}

/// PCIe link generation and lane width reported by the parent PCIe controller node.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PcieLink {
    pub current_gen: Option<u8>,
    pub current_width: Option<u8>,
    pub max_gen: Option<u8>,
    pub max_width: Option<u8>,
}

impl PcieLink {
    pub const fn has_any(self) -> bool {
        self.current_gen.is_some()
            || self.current_width.is_some()
            || self.max_gen.is_some()
            || self.max_width.is_some()
    }
}

/// Physical link transfer mode for a disk.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransferMode {
    Pcie(PcieLink),
    SataGbps(f32),
    Unknown,
}

/// Storage command standard version reported by the disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskStandard {
    Nvme { major: u16, minor: u8, tertiary: u8 },
    Ata,
    Scsi,
    Unknown,
}

/// Optional feature flags probed from non-destructive storage descriptors.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiskFeatures {
    pub trim_enabled: Option<bool>,
    pub write_cache_supported: Option<bool>,
    pub write_cache_enabled: Option<bool>,
    pub volatile_write_cache_present: Option<bool>,
    pub ata_smart_supported: Option<bool>,
    pub ncq_supported: Option<bool>,
    pub ncq_depth: Option<u16>,
}

/// Cached read-only metadata and capabilities for one physical disk.
#[derive(Debug, Clone, PartialEq)]
pub struct DiskDetails {
    pub id: DiskId,
    pub device_number: u32,
    /// Bitmask of mounted uppercase drive letters (`A` = bit 0 .. `Z` = bit 25).
    pub drive_letters: u32,
    pub model: Arc<str>,
    pub bus: StorageBus,
    pub is_virtio: bool,
    pub transfer_mode: Option<TransferMode>,
    pub standard: Option<DiskStandard>,
    pub features: DiskFeatures,
    pub capacity_bytes: Option<u64>,
}

impl DiskDetails {
    /// Returns the first displayable bus label (honestly annotating VirtIO when detected).
    pub fn write_interface_label(&self, buf: &mut String) {
        buf.clear();
        if self.is_virtio {
            if matches!(self.bus, StorageBus::Scsi) {
                buf.push_str("VirtIO SCSI");
            } else if matches!(self.bus, StorageBus::Nvme) {
                buf.push_str("VirtIO NVMe");
            } else if matches!(self.bus, StorageBus::Other(_)) {
                buf.push_str("VirtIO");
            } else {
                buf.push_str(self.bus.label());
                buf.push_str(" (VirtIO)");
            }
        } else {
            buf.push_str(self.bus.label());
        }
    }

    /// Formats `transfer_mode` into `buf` without allocating. Writes `"—"` when unavailable.
    pub fn write_transfer_mode(&self, buf: &mut String) {
        buf.clear();
        match self.transfer_mode {
            Some(TransferMode::Pcie(link)) if link.has_any() => {
                buf.push_str("PCIe");
                match (link.current_gen, link.current_width) {
                    (Some(g), Some(w)) => {
                        let _ = write!(buf, " {g}.0 x{w}");
                    }
                    (Some(g), None) => {
                        let _ = write!(buf, " {g}.0");
                    }
                    (None, Some(w)) => {
                        let _ = write!(buf, " x{w}");
                    }
                    (None, None) => {}
                }
                if let (Some(mg), Some(mw)) = (link.max_gen, link.max_width)
                    && (link.current_gen != Some(mg) || link.current_width != Some(mw))
                {
                    let _ = write!(buf, " (max {mg}.0 x{mw})");
                }
            }
            Some(TransferMode::SataGbps(gbps)) if gbps.is_finite() && gbps > 0.0 => {
                let _ = write!(buf, "SATA {gbps:.0} Gbps");
            }
            _ => buf.push('—'),
        }
    }

    /// Formats `standard` into `buf` without allocating. Writes `"—"` when unavailable.
    pub fn write_standard(&self, buf: &mut String) {
        buf.clear();
        match self.standard {
            Some(DiskStandard::Nvme {
                major,
                minor,
                tertiary,
            }) => {
                if tertiary == 0 {
                    let _ = write!(buf, "NVM Express {major}.{minor}");
                } else {
                    let _ = write!(buf, "NVM Express {major}.{minor}.{tertiary}");
                }
            }
            Some(DiskStandard::Ata) => buf.push_str("ATA"),
            Some(DiskStandard::Scsi) => buf.push_str("SCSI"),
            Some(DiskStandard::Unknown) | None => buf.push('—'),
        }
    }
}

/// Snapshot of enumerated physical disks, sorted numerically by `device_number`.
#[derive(Debug, Clone, PartialEq)]
pub struct DiskCatalog {
    pub disks: Arc<[DiskDetails]>,
}

impl Default for DiskCatalog {
    fn default() -> Self {
        Self {
            disks: Arc::from([]),
        }
    }
}

impl DiskCatalog {
    pub fn find_by_device_number(&self, device_number: u32) -> Option<&DiskDetails> {
        self.disks.iter().find(|d| d.device_number == device_number)
    }

    pub fn drive_letters_for(&self, device_number: u32) -> u32 {
        self.find_by_device_number(device_number)
            .map_or(0, |d| d.drive_letters)
    }
}

/// Decodes the NVMe Controller `VER` register (bytes 80..84) into `(major, minor, tertiary)`.
/// Returns `None` when `raw == 0`.
pub const fn decode_nvme_ver(raw: u32) -> Option<(u16, u8, u8)> {
    if raw == 0 {
        return None;
    }
    let major = (raw >> 16) as u16;
    let minor = ((raw >> 8) & 0xFF) as u8;
    let tertiary = (raw & 0xFF) as u8;
    Some((major, minor, tertiary))
}

/// Formats a drive-letter bitmask (`A` = bit 0 .. `Z` = bit 25) into `buf` (e.g. `"C: D:"`).
/// Clears `buf` first and never allocates beyond existing capacity.
pub fn format_drive_letters(mask: u32, buf: &mut String) {
    buf.clear();
    let mut first = true;
    for bit in 0..26u8 {
        if (mask & (1u32 << bit)) != 0 {
            if !first {
                buf.push(' ');
            }
            buf.push((b'A' + bit) as char);
            buf.push(':');
            first = false;
        }
    }
}

/// Converts a leading ASCII drive letter (`'A'..='Z'` or `'a'..='z'`) to its bitmask bit.
pub const fn drive_letter_bit(ch: char) -> u32 {
    if ch.is_ascii_alphabetic() {
        1u32 << (ch.to_ascii_uppercase() as u8 - b'A')
    } else {
        0
    }
}

/// Extracts the leading physical drive number from a PDH instance name
/// (e.g. `"0 C:" -> Some(0)`, `"10 D:" -> Some(10)`, `"0" -> Some(0)`, `"_Total" -> None`).
pub fn parse_disk_instance_number(instance: &str) -> Option<u32> {
    let trimmed = instance.trim_start();
    let digit_end = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if digit_end == 0 {
        return None;
    }
    if digit_end < trimmed.len() && !trimmed.as_bytes()[digit_end].is_ascii_whitespace() {
        return None;
    }
    trimmed[..digit_end].parse::<u32>().ok()
}

/// Detects VirtIO storage devices honestly from vendor/product/model or PnP instance ID.
pub fn detect_virtio(vendor: &str, product: &str, pnp_id: &str) -> bool {
    let haystacks = [vendor, product, pnp_id];
    haystacks.iter().any(|s| {
        let upper = s.to_ascii_uppercase();
        upper.contains("VIRTIO")
            || upper.contains("VIOSTOR")
            || upper.contains("VIOSCSI")
            || upper.contains("RED HAT")
    })
}

/// Probes all present physical disks and mounted drive-letter mappings in pure user mode.
pub fn probe_disk_catalog() -> DiskCatalog {
    let mounts = map_volume_mounts();
    let raw_disks = enumerate_disks();
    let mut disks = Vec::with_capacity(raw_disks.len());
    for entry in raw_disks {
        let drive_letters = mounts.get(&entry.device_number).copied().unwrap_or(0);
        disks.push(query_disk_details(&entry, drive_letters));
    }
    disks.sort_by_key(|d| d.device_number);
    disks.dedup_by_key(|d| d.device_number);
    DiskCatalog {
        disks: Arc::from(disks),
    }
}

struct EnumeratedDisk {
    device_number: u32,
    devinst: u32,
    pnp_id: String,
    interface_path: Vec<u16>,
}

#[repr(C)]
struct StorageDeviceNumber {
    device_type: u32,
    device_number: u32,
    partition_number: u32,
}

#[repr(C)]
struct StoragePropertyQuery {
    property_id: u32,
    query_type: u32,
    additional_parameters: [u8; 4],
}

#[repr(C)]
struct StorageDeviceDescriptorHeader {
    version: u32,
    size: u32,
    device_type: u8,
    device_type_modifier: u8,
    removable_media: u8,
    command_queueing: u8,
    vendor_id_offset: u32,
    product_id_offset: u32,
    product_revision_offset: u32,
    serial_number_offset: u32,
    bus_type: u32,
    raw_properties_length: u32,
}

#[repr(C)]
struct DeviceTrimDescriptor {
    version: u32,
    size: u32,
    trim_enabled: u8,
}

#[repr(C)]
struct StorageWriteCacheProperty {
    version: u32,
    size: u32,
    write_cache_type: u32,
    write_cache_enabled: u32,
    write_cache_changeable: u32,
    write_through_supported: u32,
    flush_cache_supported: u8,
    user_defined_power_protection: u8,
    nv_cache_enabled: u8,
}

#[repr(C)]
struct StorageProtocolSpecificData {
    protocol_type: u32,
    data_type: u32,
    protocol_data_request_value: u32,
    protocol_data_request_sub_value: u32,
    protocol_data_offset: u32,
    protocol_data_length: u32,
    fixed_protocol_return_data: u32,
    protocol_data_request_sub_value2: u32,
    protocol_data_request_sub_value3: u32,
    protocol_data_request_sub_value4: u32,
}

#[repr(C)]
struct StorageProtocolPropertyQuery {
    property_id: u32,
    query_type: u32,
    protocol_specific: StorageProtocolSpecificData,
}

#[repr(C)]
struct DiskExtent {
    disk_number: u32,
    starting_offset: i64,
    extent_length: i64,
}

#[repr(C)]
struct VolumeDiskExtentsHeader {
    number_of_disk_extents: u32,
    _pad: u32,
    extents: [DiskExtent; 1],
}

#[repr(C)]
struct DiskGeometry {
    cylinders: i64,
    media_type: u32,
    tracks_per_cylinder: u32,
    sectors_per_track: u32,
    bytes_per_sector: u32,
}

#[repr(C)]
struct DiskGeometryExHeader {
    geometry: DiskGeometry,
    disk_size: i64,
}

fn required_volume_extents_bytes(extent_count: usize) -> Option<usize> {
    if extent_count == 0 || extent_count > MAX_DISK_EXTENTS {
        return None;
    }
    let extents_offset = std::mem::offset_of!(VolumeDiskExtentsHeader, extents);
    let extents_bytes = extent_count.checked_mul(size_of::<DiskExtent>())?;
    extents_offset.checked_add(extents_bytes)
}

fn open_metadata_handle(path_utf16_nul: &[u16]) -> Option<OwnedHandle> {
    // SAFETY: path_utf16_nul is NUL-terminated; access=0 opens metadata-only handle without elevation.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(path_utf16_nul.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .ok()?;
    if handle == INVALID_HANDLE_VALUE || handle.is_invalid() {
        return None;
    }
    // SAFETY: CreateFileW returned a newly opened valid handle owned by us.
    Some(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

fn enumerate_disks() -> Vec<EnumeratedDisk> {
    let mut result = Vec::new();
    // SAFETY: Standard SetupAPI enumeration for present disk device interfaces.
    let Ok(dev_info) = (unsafe {
        SetupDiGetClassDevsW(
            Some(&GUID_DEVINTERFACE_DISK),
            None,
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    }) else {
        return result;
    };

    let mut index = 0u32;
    loop {
        let mut iface_data = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: dev_info is valid and iface_data.cbSize is initialized.
        let ok = unsafe {
            SetupDiEnumDeviceInterfaces(
                dev_info,
                None,
                &GUID_DEVINTERFACE_DISK,
                index,
                &mut iface_data,
            )
        };
        if ok.is_err() {
            break;
        }
        index = index.saturating_add(1);

        let mut required_bytes = 0u32;
        // SAFETY: First probe queries required byte length for interface detail struct.
        let _ = unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                None,
                0,
                Some(&mut required_bytes),
                None,
            )
        };
        if required_bytes < size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32
            || required_bytes > 65_536
        {
            continue;
        }

        let words = (required_bytes as usize).div_ceil(size_of::<u64>());
        let mut buf = vec![0u64; words];
        let detail_ptr = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
        // SAFETY: buf is 8-byte aligned and holds at least required_bytes.
        unsafe {
            (*detail_ptr).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        }
        let mut devinfo_data = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: detail_ptr and devinfo_data are properly sized and initialized.
        let ok = unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                Some(detail_ptr),
                required_bytes,
                None,
                Some(&mut devinfo_data),
            )
        };
        if ok.is_err() {
            continue;
        }

        let path_offset = std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
        // SAFETY: buf holds at least required_bytes writable/initialized bytes populated by SetupDiGetDeviceInterfaceDetailW.
        let raw_bytes = unsafe {
            std::slice::from_raw_parts(
                buf.as_ptr().cast::<u8>(),
                (required_bytes as usize).min(buf.len() * size_of::<u64>()),
            )
        };
        if raw_bytes.len() <= path_offset {
            continue;
        }
        let mut path_utf16: Vec<u16> = raw_bytes[path_offset..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_ne_bytes(c))
            .take_while(|&u| u != 0)
            .collect();
        if path_utf16.is_empty() {
            continue;
        }
        path_utf16.push(0);

        let Some(handle) = open_metadata_handle(&path_utf16) else {
            continue;
        };
        let Some(dev_num) = query_device_number(&handle) else {
            continue;
        };
        let pnp_id = get_devnode_instance_id(devinfo_data.DevInst).unwrap_or_default();
        result.push(EnumeratedDisk {
            device_number: dev_num,
            devinst: devinfo_data.DevInst,
            pnp_id,
            interface_path: path_utf16,
        });
    }

    // SAFETY: dev_info was created by SetupDiGetClassDevsW and is destroyed once here.
    let _ = unsafe { SetupDiDestroyDeviceInfoList(dev_info) };
    result
}

fn query_device_number(handle: &OwnedHandle) -> Option<u32> {
    let mut sdn = StorageDeviceNumber {
        device_type: 0,
        device_number: 0,
        partition_number: 0,
    };
    let mut returned = 0u32;
    // SAFETY: Valid handle and properly sized output struct for IOCTL_STORAGE_GET_DEVICE_NUMBER.
    let ok = unsafe {
        DeviceIoControl(
            HANDLE(handle.as_raw_handle()),
            IOCTL_STORAGE_GET_DEVICE_NUMBER,
            None,
            0,
            Some((&raw mut sdn).cast::<c_void>()),
            size_of::<StorageDeviceNumber>() as u32,
            Some(&mut returned),
            None,
        )
    };
    if ok.is_ok() && returned >= 8 && sdn.device_type == FILE_DEVICE_DISK {
        Some(sdn.device_number)
    } else {
        None
    }
}

fn get_devnode_instance_id(devinst: u32) -> Option<String> {
    let mut buf = [0u16; 512];
    // SAFETY: buf is writable for 512 UTF-16 code units.
    let cr = unsafe { CM_Get_Device_IDW(devinst, &mut buf, 0) };
    if cr != CR_SUCCESS {
        return None;
    }
    Some(crate::decode_utf16_nul(&buf))
}

fn map_volume_mounts() -> BTreeMap<u32, u32> {
    let mut map: BTreeMap<u32, u32> = BTreeMap::new();
    let mut vol_name = [0u16; 512];
    // SAFETY: vol_name is writable for 512 UTF-16 units.
    let Ok(find_handle) = (unsafe { FindFirstVolumeW(&mut vol_name) }) else {
        return fallback_drive_letter_map();
    };
    if find_handle == INVALID_HANDLE_VALUE || find_handle.is_invalid() {
        return fallback_drive_letter_map();
    }

    loop {
        let letter_mask = query_volume_drive_letters(&vol_name);
        if letter_mask != 0
            && let Some(vol_path) = strip_trailing_backslash_nul(&vol_name)
            && let Some(handle) = open_metadata_handle(&vol_path)
            && let Some(disk_nums) = query_volume_disk_numbers(&handle)
        {
            for disk_num in disk_nums {
                *map.entry(disk_num).or_insert(0) |= letter_mask;
            }
        }

        vol_name.fill(0);
        // SAFETY: find_handle is valid and vol_name is writable.
        if unsafe { FindNextVolumeW(find_handle, &mut vol_name) }.is_err() {
            break;
        }
    }

    // SAFETY: find_handle was returned by FindFirstVolumeW.
    let _ = unsafe { FindVolumeClose(find_handle) };
    if map.is_empty() {
        return fallback_drive_letter_map();
    }
    map
}

fn fallback_drive_letter_map() -> BTreeMap<u32, u32> {
    let mut map: BTreeMap<u32, u32> = BTreeMap::new();
    for idx in 0..26u8 {
        let ch = (b'A' + idx) as char;
        let path: [u16; 7] = [
            b'\\' as u16,
            b'\\' as u16,
            b'.' as u16,
            b'\\' as u16,
            ch as u16,
            b':' as u16,
            0,
        ];
        if let Some(handle) = open_metadata_handle(&path)
            && let Some(disk_nums) = query_volume_disk_numbers(&handle)
        {
            let bit = 1u32 << idx;
            for disk_num in disk_nums {
                *map.entry(disk_num).or_insert(0) |= bit;
            }
        }
    }
    map
}

fn strip_trailing_backslash_nul(vol_name: &[u16]) -> Option<Vec<u16>> {
    let len = vol_name.iter().position(|&u| u == 0)?;
    if len == 0 {
        return None;
    }
    let end = if vol_name[len - 1] == b'\\' as u16 {
        len - 1
    } else {
        len
    };
    let mut out = vol_name[..end].to_vec();
    out.push(0);
    Some(out)
}

fn query_volume_drive_letters(vol_name: &[u16]) -> u32 {
    let mut stack_buf = [0u16; 512];
    let heap_buf: Vec<u16>;
    let mut ret_len = 0u32;
    // SAFETY: vol_name is NUL-terminated and stack_buf is writable.
    let ok = unsafe {
        GetVolumePathNamesForVolumeNameW(
            PCWSTR(vol_name.as_ptr()),
            Some(&mut stack_buf),
            &mut ret_len,
        )
    };
    let slice: &[u16] = match ok {
        Ok(()) => &stack_buf,
        Err(err) => {
            let code = err.code().0 as u32 & 0xFFFF;
            if code != ERROR_MORE_DATA.0 {
                return 0;
            }
            let needed = ret_len as usize;
            if needed == 0 || needed > MAX_VOLUME_PATH_NAMES_UTF16 {
                return 0;
            }
            let mut resized = vec![0u16; needed];
            ret_len = 0;
            // SAFETY: vol_name is NUL-terminated and resized is writable for needed UTF-16 units.
            let retry = unsafe {
                GetVolumePathNamesForVolumeNameW(
                    PCWSTR(vol_name.as_ptr()),
                    Some(&mut resized),
                    &mut ret_len,
                )
            };
            if retry.is_err() {
                return 0;
            }
            heap_buf = resized;
            &heap_buf
        }
    };
    let used = (ret_len as usize).min(slice.len());
    let mut mask = 0u32;
    let mut i = 0usize;
    while i < used {
        if slice[i] == 0 {
            break;
        }
        let start = i;
        while i < used && slice[i] != 0 {
            i += 1;
        }
        let entry = &slice[start..i];
        if entry.len() == 3
            && entry[1] == b':' as u16
            && entry[2] == b'\\' as u16
            && let Some(ch) = char::from_u32(u32::from(entry[0]))
        {
            mask |= drive_letter_bit(ch);
        }
        i += 1;
    }
    mask
}

fn query_volume_disk_numbers(handle: &OwnedHandle) -> Option<Vec<u32>> {
    let mut buf = vec![0u64; 32]; // 256 bytes initially
    let extents_offset = std::mem::offset_of!(VolumeDiskExtentsHeader, extents);
    for attempt in 0..4 {
        let mut returned = 0u32;
        let out_bytes = (buf.len() * size_of::<u64>()) as u32;
        // SAFETY: buf is 8-byte aligned and holds out_bytes writable bytes.
        let res = unsafe {
            DeviceIoControl(
                HANDLE(handle.as_raw_handle()),
                IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
                None,
                0,
                Some(buf.as_mut_ptr().cast::<c_void>()),
                out_bytes,
                Some(&mut returned),
                None,
            )
        };
        match res {
            Ok(()) => {
                if (returned as usize) < size_of::<u32>() {
                    return None;
                }
                // SAFETY: returned >= size_of::<u32>() and buf is 8-byte aligned.
                let header = unsafe { &*buf.as_ptr().cast::<VolumeDiskExtentsHeader>() };
                let count = header.number_of_disk_extents as usize;
                let needed = required_volume_extents_bytes(count)?;
                if (returned as usize) < needed || needed > buf.len() * size_of::<u64>() {
                    return None;
                }
                // SAFETY: bounds checked above against both returned and buf byte length.
                let extents_ptr = unsafe {
                    buf.as_ptr()
                        .cast::<u8>()
                        .add(extents_offset)
                        .cast::<DiskExtent>()
                };
                // SAFETY: extents_ptr points to count initialized DiskExtent items inside buf.
                let extents = unsafe { std::slice::from_raw_parts(extents_ptr, count) };
                return Some(extents.iter().map(|e| e.disk_number).collect());
            }
            Err(err) => {
                let code = err.code().0 as u32 & 0xFFFF;
                if code != ERROR_MORE_DATA.0 && code != ERROR_INSUFFICIENT_BUFFER.0 {
                    return None;
                }
                if attempt == 3 {
                    return None;
                }
                let max_bytes = required_volume_extents_bytes(MAX_DISK_EXTENTS)?;
                let next_bytes = if (returned as usize) >= size_of::<u32>() {
                    // SAFETY: returned >= size_of::<u32>() and buf is 8-byte aligned.
                    let count = unsafe { *buf.as_ptr().cast::<u32>() } as usize;
                    required_volume_extents_bytes(count)?
                } else {
                    (buf.len() * size_of::<u64>())
                        .checked_mul(2)?
                        .min(max_bytes)
                };
                let next_words = next_bytes.div_ceil(size_of::<u64>());
                if next_words <= buf.len() {
                    let max_words = max_bytes.div_ceil(size_of::<u64>());
                    let doubled = buf.len().checked_mul(2)?.min(max_words);
                    if doubled <= buf.len() {
                        return None;
                    }
                    buf.resize(doubled, 0);
                } else {
                    buf.resize(next_words, 0);
                }
            }
        }
    }
    None
}

fn query_disk_details(entry: &EnumeratedDisk, drive_letters: u32) -> DiskDetails {
    let id = if !entry.pnp_id.is_empty() {
        DiskId::from_instance_id(&entry.pnp_id)
    } else {
        DiskId(u64::from(entry.device_number))
    };

    let Some(handle) = open_metadata_handle(&entry.interface_path) else {
        let is_virtio = detect_virtio("", "", &entry.pnp_id);
        return DiskDetails {
            id,
            device_number: entry.device_number,
            drive_letters,
            model: Arc::from(""),
            bus: StorageBus::Other(0),
            is_virtio,
            transfer_mode: None,
            standard: None,
            features: DiskFeatures::default(),
            capacity_bytes: None,
        };
    };

    let (vendor, product, bus_raw) = query_device_descriptor(&handle).unwrap_or_default();
    let bus = StorageBus::from_win32(bus_raw);
    let is_virtio = detect_virtio(&vendor, &product, &entry.pnp_id);
    let model = format_model_name(&vendor, &product);
    let capacity_bytes = query_capacity_bytes(&handle);

    let mut features = DiskFeatures {
        trim_enabled: query_trim_enabled(&handle),
        ..Default::default()
    };
    if let Some((supported, enabled)) = query_write_cache(&handle) {
        features.write_cache_supported = Some(supported);
        features.write_cache_enabled = Some(enabled);
    }

    let mut standard = match bus {
        StorageBus::Sata | StorageBus::Ata | StorageBus::Atapi => Some(DiskStandard::Ata),
        StorageBus::Sas | StorageBus::Scsi => Some(DiskStandard::Scsi),
        _ => None,
    };
    let mut transfer_mode = None;

    if bus == StorageBus::Nvme {
        if let Some((ver, vwc_present)) = query_nvme_identify(&handle) {
            if let Some((major, minor, tertiary)) = decode_nvme_ver(ver) {
                standard = Some(DiskStandard::Nvme {
                    major,
                    minor,
                    tertiary,
                });
            }
            features.volatile_write_cache_present = Some(vwc_present);
        }
        if let Some(link) = query_parent_pcie_link(entry.devinst) {
            transfer_mode = Some(TransferMode::Pcie(link));
        }
    }

    DiskDetails {
        id,
        device_number: entry.device_number,
        drive_letters,
        model: Arc::from(model),
        bus,
        is_virtio,
        transfer_mode,
        standard,
        features,
        capacity_bytes,
    }
}

fn format_model_name(vendor: &str, product: &str) -> String {
    let v = vendor.trim();
    let p = product.trim();
    if v.is_empty() {
        p.to_owned()
    } else if p.is_empty() {
        v.to_owned()
    } else if p.to_ascii_uppercase().starts_with(&v.to_ascii_uppercase()) {
        p.to_owned()
    } else {
        format!("{v} {p}")
    }
}

fn read_cstr_at(bytes: &[u8], offset: u32) -> String {
    let off = offset as usize;
    if off == 0 || off >= bytes.len() {
        return String::new();
    }
    let slice = &bytes[off..];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).trim().to_owned()
}

fn query_device_descriptor(handle: &OwnedHandle) -> Option<(String, String, u32)> {
    let query = StoragePropertyQuery {
        property_id: STORAGE_DEVICE_PROPERTY,
        query_type: PROPERTY_STANDARD_QUERY,
        additional_parameters: [0; 4],
    };
    let mut buf = vec![0u64; 128]; // 1024 bytes
    let mut returned = 0u32;
    // SAFETY: query and buf are valid, aligned, and properly sized.
    let ok = unsafe {
        DeviceIoControl(
            HANDLE(handle.as_raw_handle()),
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const query).cast::<c_void>()),
            size_of::<StoragePropertyQuery>() as u32,
            Some(buf.as_mut_ptr().cast::<c_void>()),
            (buf.len() * size_of::<u64>()) as u32,
            Some(&mut returned),
            None,
        )
    };
    if ok.is_err() || (returned as usize) < size_of::<StorageDeviceDescriptorHeader>() {
        return None;
    }
    // SAFETY: returned bytes are within buf's initialized capacity.
    let bytes = unsafe {
        std::slice::from_raw_parts(
            buf.as_ptr().cast::<u8>(),
            (returned as usize).min(buf.len() * size_of::<u64>()),
        )
    };
    // SAFETY: bytes.len() >= size_of::<StorageDeviceDescriptorHeader>() and buf is 8-byte aligned.
    let header = unsafe { &*bytes.as_ptr().cast::<StorageDeviceDescriptorHeader>() };
    let vendor = read_cstr_at(bytes, header.vendor_id_offset);
    let product = read_cstr_at(bytes, header.product_id_offset);
    Some((vendor, product, header.bus_type))
}

fn query_capacity_bytes(handle: &OwnedHandle) -> Option<u64> {
    let mut buf = [0u64; 64]; // 512 bytes for DISK_GEOMETRY_EX + trailing optional Data
    let mut returned = 0u32;
    // SAFETY: buf is 8-byte aligned and holds 512 writable bytes for IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
    // which requires only FILE_ANY_ACCESS and succeeds on an access=0 metadata handle.
    let ok = unsafe {
        DeviceIoControl(
            HANDLE(handle.as_raw_handle()),
            IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
            None,
            0,
            Some(buf.as_mut_ptr().cast::<c_void>()),
            (buf.len() * size_of::<u64>()) as u32,
            Some(&mut returned),
            None,
        )
    };
    if ok.is_err() || (returned as usize) < size_of::<DiskGeometryExHeader>() {
        return None;
    }
    // SAFETY: buf is 8-byte aligned and returned >= size_of::<DiskGeometryExHeader>().
    let header = unsafe { &*buf.as_ptr().cast::<DiskGeometryExHeader>() };
    if header.disk_size > 0 {
        Some(header.disk_size as u64)
    } else {
        None
    }
}

fn query_trim_enabled(handle: &OwnedHandle) -> Option<bool> {
    let query = StoragePropertyQuery {
        property_id: STORAGE_DEVICE_TRIM_PROPERTY,
        query_type: PROPERTY_STANDARD_QUERY,
        additional_parameters: [0; 4],
    };
    let mut desc = DeviceTrimDescriptor {
        version: 0,
        size: 0,
        trim_enabled: 0,
    };
    let mut returned = 0u32;
    // SAFETY: query and desc are valid and properly sized.
    let ok = unsafe {
        DeviceIoControl(
            HANDLE(handle.as_raw_handle()),
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const query).cast::<c_void>()),
            size_of::<StoragePropertyQuery>() as u32,
            Some((&raw mut desc).cast::<c_void>()),
            size_of::<DeviceTrimDescriptor>() as u32,
            Some(&mut returned),
            None,
        )
    };
    if ok.is_ok() && returned >= 9 {
        Some(desc.trim_enabled != 0)
    } else {
        None
    }
}

fn query_write_cache(handle: &OwnedHandle) -> Option<(bool, bool)> {
    let query = StoragePropertyQuery {
        property_id: STORAGE_DEVICE_WRITE_CACHE_PROPERTY,
        query_type: PROPERTY_STANDARD_QUERY,
        additional_parameters: [0; 4],
    };
    let mut desc = StorageWriteCacheProperty {
        version: 0,
        size: 0,
        write_cache_type: 0,
        write_cache_enabled: 0,
        write_cache_changeable: 0,
        write_through_supported: 0,
        flush_cache_supported: 0,
        user_defined_power_protection: 0,
        nv_cache_enabled: 0,
    };
    let mut returned = 0u32;
    // SAFETY: query and desc are valid and properly sized.
    let ok = unsafe {
        DeviceIoControl(
            HANDLE(handle.as_raw_handle()),
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const query).cast::<c_void>()),
            size_of::<StoragePropertyQuery>() as u32,
            Some((&raw mut desc).cast::<c_void>()),
            size_of::<StorageWriteCacheProperty>() as u32,
            Some(&mut returned),
            None,
        )
    };
    if ok.is_err() || returned < 16 {
        return None;
    }
    // WriteCacheType: 0 = Unknown, 1 = None, 2 = WriteBack, 3 = WriteThrough
    // WriteCacheEnable: 0 = Unknown, 1 = Disabled, 2 = Enabled
    let supported = match desc.write_cache_type {
        1 => false,
        2 | 3 => true,
        _ => return None,
    };
    let enabled = match desc.write_cache_enabled {
        1 => false,
        2 => true,
        _ => return None,
    };
    Some((supported, enabled))
}

fn query_nvme_identify(handle: &OwnedHandle) -> Option<(u32, bool)> {
    let header_size = size_of::<StorageProtocolPropertyQuery>();
    let total_words = (header_size + NVME_IDENTIFY_LEN).div_ceil(size_of::<u64>());
    let mut buf = vec![0u64; total_words];
    let query_ptr = buf.as_mut_ptr().cast::<StorageProtocolPropertyQuery>();
    // SAFETY: buf holds header_size + NVME_IDENTIFY_LEN zero-initialized bytes.
    unsafe {
        (*query_ptr) = StorageProtocolPropertyQuery {
            property_id: STORAGE_ADAPTER_PROTOCOL_SPECIFIC_PROP_ID,
            query_type: PROPERTY_STANDARD_QUERY,
            protocol_specific: StorageProtocolSpecificData {
                protocol_type: PROTOCOL_TYPE_NVME,
                data_type: NVME_DATA_TYPE_IDENTIFY,
                protocol_data_request_value: NVME_IDENTIFY_CNS_CONTROLLER,
                protocol_data_request_sub_value: 0,
                protocol_data_offset: size_of::<StorageProtocolSpecificData>() as u32,
                protocol_data_length: NVME_IDENTIFY_LEN as u32,
                fixed_protocol_return_data: 0,
                protocol_data_request_sub_value2: 0,
                protocol_data_request_sub_value3: 0,
                protocol_data_request_sub_value4: 0,
            },
        };
    }
    let buf_bytes = (buf.len() * size_of::<u64>()) as u32;
    let mut returned = 0u32;
    // SAFETY: Same buffer is used for input query and output descriptor per WDK contract.
    let ok = unsafe {
        DeviceIoControl(
            HANDLE(handle.as_raw_handle()),
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(buf.as_ptr().cast::<c_void>()),
            buf_bytes,
            Some(buf.as_mut_ptr().cast::<c_void>()),
            buf_bytes,
            Some(&mut returned),
            None,
        )
    };
    if ok.is_err() {
        return None;
    }
    // SAFETY: returned bytes are within buf's initialized capacity.
    let bytes = unsafe {
        std::slice::from_raw_parts(
            buf.as_ptr().cast::<u8>(),
            (returned as usize).min(buf.len() * size_of::<u64>()),
        )
    };
    // Response starts with Version (u32), Size (u32), then StorageProtocolSpecificData.
    if bytes.len() < 8 + size_of::<StorageProtocolSpecificData>() {
        return None;
    }
    let proto_offset = 8usize;
    // SAFETY: length verified above; read_unaligned avoids alignment requirements.
    let proto = unsafe {
        std::ptr::read_unaligned(
            bytes[proto_offset..]
                .as_ptr()
                .cast::<StorageProtocolSpecificData>(),
        )
    };
    let data_start = proto_offset.checked_add(proto.protocol_data_offset as usize)?;
    let data_len = proto.protocol_data_length as usize;
    if data_len < 526 || data_start.checked_add(data_len)? > bytes.len() {
        return None;
    }
    let data = &bytes[data_start..data_start + data_len];
    let ver = u32::from_le_bytes([data[80], data[81], data[82], data[83]]);
    let vwc_present = (data[525] & 1) != 0;
    Some((ver, vwc_present))
}

fn query_parent_pcie_link(mut devinst: u32) -> Option<PcieLink> {
    for _ in 0..4 {
        let mut parent = 0u32;
        // SAFETY: Standard ConfigMgr tree walk up to root.
        let cr = unsafe { CM_Get_Parent(&mut parent, devinst, 0) };
        if cr != CR_SUCCESS || parent == 0 || parent == devinst {
            break;
        }
        devinst = parent;
        let link = PcieLink {
            current_gen: query_devnode_u8(devinst, &DEVPKEY_PCI_CURRENT_LINK_SPEED),
            current_width: query_devnode_u8(devinst, &DEVPKEY_PCI_CURRENT_LINK_WIDTH),
            max_gen: query_devnode_u8(devinst, &DEVPKEY_PCI_MAX_LINK_SPEED),
            max_width: query_devnode_u8(devinst, &DEVPKEY_PCI_MAX_LINK_WIDTH),
        };
        if link.has_any() {
            return Some(link);
        }
    }
    None
}

fn query_devnode_u8(devinst: u32, key: &windows::Win32::Foundation::DEVPROPKEY) -> Option<u8> {
    let mut prop_type = DEVPROPTYPE::default();
    let mut buf = [0u8; 8];
    let mut buf_len = buf.len() as u32;
    // SAFETY: buf is writable for 8 bytes and prop_type is initialized.
    let cr = unsafe {
        CM_Get_DevNode_PropertyW(
            devinst,
            key,
            &mut prop_type,
            Some(buf.as_mut_ptr()),
            &mut buf_len,
            0,
        )
    };
    if cr != CR_SUCCESS {
        return None;
    }
    let val = if prop_type == DEVPROP_TYPE_BYTE && buf_len >= 1 {
        u32::from(buf[0])
    } else if prop_type == DEVPROP_TYPE_UINT16 && buf_len >= 2 {
        u32::from(u16::from_le_bytes([buf[0], buf[1]]))
    } else if prop_type == DEVPROP_TYPE_UINT32 && buf_len >= 4 {
        u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]])
    } else {
        return None;
    };
    if val == 0 || val > u32::from(u8::MAX) {
        None
    } else {
        Some(val as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_nvme_ver_handles_standard_and_zero() {
        assert_eq!(decode_nvme_ver(0x0001_0400), Some((1, 4, 0)));
        assert_eq!(decode_nvme_ver(0x0002_0000), Some((2, 0, 0)));
        assert_eq!(decode_nvme_ver(0x0001_0301), Some((1, 3, 1)));
        assert_eq!(decode_nvme_ver(0), None);
    }

    #[test]
    fn format_drive_letters_handles_empty_single_and_multi() {
        let mut buf = String::with_capacity(32);
        format_drive_letters(0, &mut buf);
        assert_eq!(buf, "");

        let c_mask = drive_letter_bit('C');
        format_drive_letters(c_mask, &mut buf);
        assert_eq!(buf, "C:");

        let cd_mask = drive_letter_bit('c') | drive_letter_bit('D');
        format_drive_letters(cd_mask, &mut buf);
        assert_eq!(buf, "C: D:");
    }

    #[test]
    fn parse_disk_instance_number_parses_leading_integers() {
        assert_eq!(parse_disk_instance_number("0 C:"), Some(0));
        assert_eq!(parse_disk_instance_number("10 D: E:"), Some(10));
        assert_eq!(parse_disk_instance_number("2"), Some(2));
        assert_eq!(parse_disk_instance_number("_Total"), None);
        assert_eq!(parse_disk_instance_number(""), None);
        assert_eq!(parse_disk_instance_number("0x1"), None);
    }

    #[test]
    fn storage_bus_and_formatting_preserve_none() {
        let detail = DiskDetails {
            id: DiskId(1),
            device_number: 0,
            drive_letters: drive_letter_bit('C') | drive_letter_bit('D'),
            model: Arc::from("Red Hat VirtIO"),
            bus: StorageBus::Scsi,
            is_virtio: true,
            transfer_mode: None,
            standard: None,
            features: DiskFeatures::default(),
            capacity_bytes: None,
        };
        let mut buf = String::with_capacity(64);
        detail.write_interface_label(&mut buf);
        assert_eq!(buf, "VirtIO SCSI");
        detail.write_transfer_mode(&mut buf);
        assert_eq!(buf, "—");
        detail.write_standard(&mut buf);
        assert_eq!(buf, "—");
        assert_eq!(detail.features.trim_enabled, None);
        assert_eq!(detail.features.write_cache_enabled, None);
        assert_eq!(detail.features.volatile_write_cache_present, None);
    }

    #[test]
    fn detects_virtio_variants() {
        assert!(detect_virtio("Red Hat", "VirtIO", ""));
        assert!(detect_virtio("", "", "SCSI\\DISK&VEN_VIRTIO&PROD_DISK"));
        assert!(!detect_virtio("Samsung", "SSD 990 PRO", "NVME\\VEN_144D"));
    }

    #[test]
    fn required_volume_extents_bytes_checks_size_cap_and_overflow() {
        let header_off = std::mem::offset_of!(VolumeDiskExtentsHeader, extents);
        assert_eq!(header_off, 8);
        assert_eq!(required_volume_extents_bytes(0), None);
        assert_eq!(
            required_volume_extents_bytes(1),
            Some(8 + size_of::<DiskExtent>())
        );
        // 86 extents exceeds a 2048-byte buffer (8 + 86 * 24 = 2072).
        let bytes_86 = required_volume_extents_bytes(86).expect("86 extents should be allowed");
        assert!(bytes_86 > 2048);
        assert_eq!(bytes_86, 8 + 86 * size_of::<DiskExtent>());
        assert!(required_volume_extents_bytes(MAX_DISK_EXTENTS).is_some());
        assert_eq!(required_volume_extents_bytes(MAX_DISK_EXTENTS + 1), None);
        assert_eq!(required_volume_extents_bytes(usize::MAX), None);
    }

    #[test]
    #[ignore = "live machine probe"]
    fn live_disk_catalog_sanity_check() {
        let catalog = probe_disk_catalog();
        assert!(
            !catalog.disks.is_empty(),
            "expected at least one physical disk"
        );
        let mut letters = String::new();
        for d in catalog.disks.iter() {
            format_drive_letters(d.drive_letters, &mut letters);
            let mut iface = String::new();
            d.write_interface_label(&mut iface);
            let mut xfer = String::new();
            d.write_transfer_mode(&mut xfer);
            let mut std_s = String::new();
            d.write_standard(&mut std_s);
            println!(
                "disk #{} model={:?} bus={:?} iface={} virtio={} letters={} xfer={} std={} cap={:?} features={:?}",
                d.device_number,
                d.model,
                d.bus,
                iface,
                d.is_virtio,
                letters,
                xfer,
                std_s,
                d.capacity_bytes,
                d.features
            );
        }
    }
}
