//! Zero-driver hardware sensor suite:
//! - Optional third-party officially signed PawnIO driver status detection
//!   (never bundles or installs any custom kernel `.sys` driver).
//! - Dynamic AMD ADL2 (`atiadlxx.dll`) GPU telemetry (temperature, hotspot, clocks,
//!   power, fan RPM/%, activity).
//! - Dynamic Intel IGCL (`ControlLib.dll`) GPU telemetry (temperature, fan RPM/%).
//! - Designed to complement existing NVML (`gpu.rs`) and privileged S.M.A.R.T. (`smart.rs`)
//!   queries served over `VeltService`.

use std::collections::HashSet;
use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;

use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_INVALID_DATA, FreeLibrary, HANDLE, HMODULE,
    INVALID_HANDLE_VALUE,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::core::{HSTRING, PCWSTR, s, w};

use crate::CoreError;
use crate::trust::{SignatureStatus, verify_process_trust};

pub(crate) const MAX_VENDOR_GPUS: usize = 64;

const MAX_ADL_ADAPTERS: usize = 250;
const ADL_OK: i32 = 0;
const ADL_ADAPTER_INFO_SIZE: usize = 1572;
const ADL_PMLOG_STRUCT_SIZE: i32 = 4 + 256 * 8;
type FarProc = unsafe extern "system" fn() -> isize;
const ADL_PMLOG_BUFFER_SIZE: usize = 16_384;
const ADL_ALLOC_MAX_BYTES: usize = 16 * 1024 * 1024;

// Official AMD ADL_PMLOG_* sensor indices (adl_defines.h).
const ADL_PMLOG_CLK_GFXCLK: usize = 1;
const ADL_PMLOG_CLK_MEMCLK: usize = 2;
const ADL_PMLOG_TEMPERATURE_EDGE: usize = 8;
const ADL_PMLOG_FAN_RPM: usize = 14;
const ADL_PMLOG_FAN_PERCENTAGE: usize = 15;
const ADL_PMLOG_GFX_ACTIVITY: usize = 19;
const ADL_PMLOG_ASIC_POWER: usize = 23;
const ADL_PMLOG_TEMPERATURE_HOTSPOT: usize = 27;
const ADL_PMLOG_BOARD_POWER: usize = 73;

const CTL_RESULT_SUCCESS: i32 = 0;
const CTL_INIT_FLAG_USE_LEVEL_ZERO: u32 = 1 << 0;
const CTL_FAN_SPEED_UNITS_RPM: i32 = 0;
const CTL_FAN_SPEED_UNITS_PERCENT: i32 = 1;
const MAX_IGCL_DEVICES: usize = 32;
const MAX_IGCL_SENSORS_PER_DEVICE: usize = 32;

/// Vendor API backend that produced a GPU sensor reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuSensorVendor {
    AmdAdl2,
    IntelIgcl,
}

impl GpuSensorVendor {
    pub const fn wire_code(self) -> u8 {
        match self {
            Self::AmdAdl2 => 1,
            Self::IntelIgcl => 2,
        }
    }

    pub const fn from_wire_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::AmdAdl2),
            2 => Some(Self::IntelIgcl),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::AmdAdl2 => "AMD ADL2",
            Self::IntelIgcl => "Intel IGCL",
        }
    }
}

/// Detection status of optional third-party officially signed PawnIO.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnIoStatus {
    pub installed: bool,
    pub driver_running: bool,
    pub version: Option<u32>,
    pub library_path: Option<String>,
    pub detail: String,
}

/// Unified vendor GPU sensor snapshot returned by AMD ADL2 or Intel IGCL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VendorGpuSensorReading {
    pub vendor: GpuSensorVendor,
    pub adapter_index: u32,
    pub name: String,
    pub pci_bus: Option<u32>,
    pub pci_device: Option<u32>,
    pub pci_function: Option<u32>,
    pub temperature_celsius: Option<i32>,
    pub hotspot_celsius: Option<i32>,
    pub gfx_clock_mhz: Option<u32>,
    pub mem_clock_mhz: Option<u32>,
    pub power_mw: Option<u32>,
    pub fan_rpm: Option<u32>,
    pub fan_percent: Option<u8>,
    pub gpu_activity_percent: Option<u8>,
}

/// Combined hardware sensor probe result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardwareSensorSnapshot {
    pub pawnio: PawnIoStatus,
    pub vendor_gpus: Vec<VendorGpuSensorReading>,
}

/// Resolved sensor values for the primary GPU, merging native vendor telemetry
/// with NVML-backed summary fields without duplicating adapter selection logic.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GpuSensorSummary {
    pub temperature_celsius: Option<i32>,
    pub power_watts: Option<f32>,
    pub gfx_clock_mhz: Option<u32>,
    pub fan_rpm: Option<u32>,
    pub fan_percent: Option<u8>,
}

/// Selects the vendor sensor reading matching `adapter` by PCI location or vendor.
/// Returns `None` for adapters without a matching vendor reader (for example NVIDIA
/// adapters, whose telemetry is already present on `GpuAdapterSample` from NVML).
pub fn matching_vendor_gpu_for_adapter<'a>(
    adapter: &crate::GpuAdapterSample,
    vendor_gpus: &'a [VendorGpuSensorReading],
) -> Option<&'a VendorGpuSensorReading> {
    if let (Some(bus), Some(device), Some(function)) =
        (adapter.pci_bus, adapter.pci_device, adapter.pci_function)
        && let Some(found) = vendor_gpus.iter().find(|gpu| {
            gpu.pci_bus == Some(bus)
                && gpu.pci_device == Some(device)
                && gpu.pci_function == Some(function)
        })
    {
        return Some(found);
    }
    let vendor = match adapter.vendor_id {
        0x1002 => GpuSensorVendor::AmdAdl2,
        0x8086 => GpuSensorVendor::IntelIgcl,
        _ => return None,
    };
    vendor_gpus.iter().find(|gpu| gpu.vendor == vendor)
}

impl GpuSensorSummary {
    pub fn resolve(
        adapter: Option<&crate::GpuAdapterSample>,
        vendor_gpus: &[VendorGpuSensorReading],
    ) -> Self {
        let mut out = Self::default();
        if let Some(adapter) = adapter {
            out.temperature_celsius = adapter.temp_celsius.and_then(|t| i32::try_from(t).ok());
            out.power_watts = adapter.power_watts;
            out.gfx_clock_mhz = adapter.core_clock_mhz;
        }
        if let Some(vendor_gpu) = match adapter {
            Some(adapter) => matching_vendor_gpu_for_adapter(adapter, vendor_gpus),
            None => vendor_gpus.first(),
        } {
            if let Some(temp) = vendor_gpu.temperature_celsius
                && (0..=150).contains(&temp)
            {
                out.temperature_celsius = Some(temp);
            }
            if let Some(power_mw) = vendor_gpu.power_mw {
                out.power_watts = Some(power_mw as f32 / 1000.0);
            }
            if let Some(clock) = vendor_gpu.gfx_clock_mhz {
                out.gfx_clock_mhz = Some(clock);
            }
            out.fan_rpm = vendor_gpu.fan_rpm;
            out.fan_percent = vendor_gpu.fan_percent;
        }
        out
    }
}

// --- Optional Third-Party Signed PawnIO Detection ---

type PawnIoVersionFn = unsafe extern "C" fn(version: *mut u32) -> i32;
type PawnIoOpenFn = unsafe extern "C" fn(handle: *mut HANDLE) -> i32;
type PawnIoCloseFn = unsafe extern "C" fn(handle: HANDLE) -> i32;

struct OwnedLibrary(HMODULE);

impl Drop for OwnedLibrary {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: self.0 was loaded by LoadLibraryW / LoadLibraryExW and is freed once.
            let _ = unsafe { FreeLibrary(self.0) };
        }
    }
}

fn check_pawnio_service_registered() -> bool {
    let mut key = HKEY::default();
    // SAFETY: Standard HKLM read-only registry check for the third-party PawnIO service key.
    let err = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            w!(r"SYSTEM\CurrentControlSet\Services\PawnIO"),
            Some(0),
            KEY_READ,
            &mut key,
        )
    };
    if err.is_ok() {
        // SAFETY: key was opened by RegOpenKeyExW above.
        let _ = unsafe { RegCloseKey(key) };
        true
    } else {
        false
    }
}

fn is_valid_handle(h: HANDLE) -> bool {
    !h.is_invalid() && !h.0.is_null()
}

fn system32_dir() -> String {
    let mut buf = [0u16; 260];
    // SAFETY: GetSystemDirectoryW writes at most buf.len() UTF-16 code units.
    let len = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if len > 0 && len < buf.len() {
        String::from_utf16_lossy(&buf[..len])
    } else {
        r"C:\Windows\System32".to_owned()
    }
}

enum PawnIoLibLoad {
    Loaded {
        lib: OwnedLibrary,
        path: String,
        signer: Option<String>,
    },
    Untrusted {
        path: String,
        reason: String,
    },
    NotFound,
}

fn try_load_verified_pawnio_library() -> PawnIoLibLoad {
    let sys_path = format!(r"{}\PawnIOLib.dll", system32_dir());
    let pf_path = r"C:\Program Files\PawnIO\PawnIOLib.dll".to_owned();

    let candidates: [(&str, bool); 2] = [(&sys_path, true), (&pf_path, false)];
    for (path, is_system32) in candidates {
        if !Path::new(path).is_file() {
            continue;
        }
        // Verify Authenticode signature via WinVerifyTrust before loading any executable code.
        let trust = verify_process_trust(path, "PawnIOLib.dll");
        if trust.status != SignatureStatus::Verified {
            return PawnIoLibLoad::Untrusted {
                path: path.to_owned(),
                reason: format!(
                    "PawnIOLib.dll Authenticode verification failed ({:?})",
                    trust.status
                ),
            };
        }

        let wide = HSTRING::from(path);
        let flags = if is_system32 {
            LOAD_LIBRARY_SEARCH_SYSTEM32
        } else {
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32
        };
        // SAFETY: Absolute path was verified via WinVerifyTrust and restricted to safe DLL search flags.
        if let Ok(h) = unsafe { LoadLibraryExW(PCWSTR(wide.as_ptr()), None, flags) } {
            return PawnIoLibLoad::Loaded {
                lib: OwnedLibrary(h),
                path: path.to_owned(),
                signer: trust.signer,
            };
        }
    }
    PawnIoLibLoad::NotFound
}

/// Probes whether the optional third-party officially signed PawnIO driver and
/// `PawnIOLib.dll` are installed and reachable. Never installs or modifies drivers.
pub fn probe_pawnio_status() -> PawnIoStatus {
    let service_present = check_pawnio_service_registered();
    let (lib, lib_path, signer) = match try_load_verified_pawnio_library() {
        PawnIoLibLoad::Loaded { lib, path, signer } => (lib, path, signer),
        PawnIoLibLoad::Untrusted { path, reason } => {
            return PawnIoStatus {
                installed: false,
                driver_running: false,
                version: None,
                library_path: Some(path),
                detail: reason,
            };
        }
        PawnIoLibLoad::NotFound => {
            return PawnIoStatus {
                installed: service_present,
                driver_running: false,
                version: None,
                library_path: None,
                detail: if service_present {
                    "PawnIO service registered, but PawnIOLib.dll was not found".to_owned()
                } else {
                    "Optional third-party signed PawnIO not installed".to_owned()
                },
            };
        }
    };

    // SAFETY: Resolving documented C exports from verified PawnIOLib.dll.
    let version = unsafe {
        GetProcAddress(lib.0, s!("pawnio_version")).and_then(|f| {
            let version_fn: PawnIoVersionFn = std::mem::transmute(f);
            let mut v = 0u32;
            (version_fn(&mut v) >= 0).then_some(v)
        })
    };

    let mut driver_running = false;
    let mut open_hr: Option<i32> = None;
    // SAFETY: Resolving pawnio_open/pawnio_close and immediately closing any valid opened handle.
    unsafe {
        if let (Some(open_sym), Some(close_sym)) = (
            GetProcAddress(lib.0, s!("pawnio_open")),
            GetProcAddress(lib.0, s!("pawnio_close")),
        ) {
            let open_fn: PawnIoOpenFn = std::mem::transmute(open_sym);
            let close_fn: PawnIoCloseFn = std::mem::transmute(close_sym);
            let mut h = INVALID_HANDLE_VALUE;
            let hr = open_fn(&mut h);
            open_hr = Some(hr);
            if hr >= 0 && is_valid_handle(h) {
                driver_running = true;
                let _ = close_fn(h);
            }
        }
    }

    let signer_suffix = signer
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| format!(", signed by {s}"))
        .unwrap_or_default();
    let detail = if driver_running {
        match version {
            Some(v) => format!(
                "PawnIO ready (v{}.{}.{}{signer_suffix})",
                (v >> 16) & 0xFF,
                (v >> 8) & 0xFF,
                v & 0xFF
            ),
            None => format!("PawnIO driver reachable{signer_suffix}"),
        }
    } else if let Some(hr) = open_hr {
        format!(
            "PawnIOLib.dll verified{signer_suffix}, driver unavailable (HRESULT 0x{:08X})",
            hr as u32
        )
    } else {
        "PawnIOLib.dll verified, missing expected exports".to_owned()
    };

    PawnIoStatus {
        installed: true,
        driver_running,
        version,
        library_path: Some(lib_path),
        detail,
    }
}

// Optional PawnIO driver status probing is available through `probe_pawnio_status`.
// Module execution is intentionally removed until signed sensor modules are bundled.

// --- Dynamic AMD ADL2 (`atiadlxx.dll`) GPU Sensor Reader ---

type AdlMainMallocCallback = unsafe extern "C" fn(size: i32) -> *mut c_void;
type Adl2MainControlCreateFn = unsafe extern "C" fn(
    callback: AdlMainMallocCallback,
    enum_connected_adapters: i32,
    context: *mut *mut c_void,
) -> i32;
type Adl2MainControlDestroyFn = unsafe extern "C" fn(context: *mut c_void) -> i32;
type Adl2AdapterNumberOfAdaptersGetFn =
    unsafe extern "C" fn(context: *mut c_void, num_adapters: *mut i32) -> i32;
type Adl2AdapterAdapterInfoGetFn =
    unsafe extern "C" fn(context: *mut c_void, info: *mut u8, input_size: i32) -> i32;
type Adl2NewQueryPmLogDataGetFn =
    unsafe extern "C" fn(context: *mut c_void, adapter_index: i32, output: *mut u8) -> i32;

unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
}

/// C-runtime `malloc` allocator callback required by the AMD ADL2 SDK (`ADL_Main_Memory_Alloc`).
///
/// Ownership contract: ADL2 only invokes this callback for APIs that return ADL-allocated buffers
/// (none of our read-only queries invoke it) or internal CRT-compatible buffers freed with `free`.
/// Using CRT `malloc` matches the official ADL2 SDK sample contract and avoids cross-heap mismatch.
unsafe extern "C" fn adl_crt_malloc(size: i32) -> *mut c_void {
    if size <= 0 || (size as usize) > ADL_ALLOC_MAX_BYTES {
        return std::ptr::null_mut();
    }
    let byte_len = size as usize;
    // SAFETY: Standard C runtime `malloc` matching AMD ADL2's `ADL_Main_Memory_Alloc` contract.
    let ptr = unsafe { malloc(byte_len) };
    if !ptr.is_null() {
        // SAFETY: `ptr` points to `byte_len` newly allocated writable bytes.
        unsafe { std::ptr::write_bytes(ptr.cast::<u8>(), 0, byte_len) };
    }
    ptr
}

struct Adl2Session {
    _lib: OwnedLibrary,
    context: *mut c_void,
    destroy: Adl2MainControlDestroyFn,
    num_adapters: Adl2AdapterNumberOfAdaptersGetFn,
    adapter_info: Adl2AdapterAdapterInfoGetFn,
    query_pmlog: Adl2NewQueryPmLogDataGetFn,
}

impl Drop for Adl2Session {
    fn drop(&mut self) {
        if !self.context.is_null() {
            // SAFETY: self.context was created by ADL2_Main_Control_Create; destroy before DLL unload.
            let _ = unsafe { (self.destroy)(self.context) };
        }
    }
}

fn read_i32_le(buf: &[u8], off: usize) -> Option<i32> {
    let s = buf.get(off..off + 4)?;
    Some(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_cstr_trimmed(buf: &[u8], off: usize, max_len: usize) -> String {
    let Some(slice) = buf.get(off..buf.len().min(off + max_len)) else {
        return String::new();
    };
    let nul = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..nul]).trim().to_owned()
}

fn parse_adl_pmlog_buffer(buf: &[u8]) -> Option<[(bool, i32); 256]> {
    if buf.len() < 4 + 256 * 8 {
        return None;
    }
    let mut out = [(false, 0i32); 256];
    for (i, slot) in out.iter_mut().enumerate() {
        let base = 4 + i * 8;
        let supported = read_i32_le(buf, base)?;
        let value = read_i32_le(buf, base + 4)?;
        if supported != 0 {
            *slot = (true, value);
        }
    }
    Some(out)
}

fn pmlog_value(sensors: &[(bool, i32); 256], idx: usize) -> Option<i32> {
    sensors.get(idx).and_then(|&(ok, val)| ok.then_some(val))
}

/// Queries AMD Radeon GPU hardware sensors dynamically via `atiadlxx.dll` (ADL2).
/// Returns an empty list if no AMD driver or GPU is present.
pub fn query_amd_adl2_sensors() -> Vec<VendorGpuSensorReading> {
    // SAFETY: LOAD_LIBRARY_SEARCH_SYSTEM32 loads only the system-installed AMD driver DLL.
    let Ok(hmod) =
        (unsafe { LoadLibraryExW(w!("atiadlxx.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) })
    else {
        return Vec::new();
    };
    let lib = OwnedLibrary(hmod);

    // SAFETY: Resolving standard C exports from atiadlxx.dll.
    let (create, destroy, num_adapters, adapter_info, query_pmlog) = unsafe {
        let (Some(c), Some(d), Some(n), Some(a), Some(p)) = (
            GetProcAddress(lib.0, s!("ADL2_Main_Control_Create")),
            GetProcAddress(lib.0, s!("ADL2_Main_Control_Destroy")),
            GetProcAddress(lib.0, s!("ADL2_Adapter_NumberOfAdapters_Get")),
            GetProcAddress(lib.0, s!("ADL2_Adapter_AdapterInfo_Get")),
            GetProcAddress(lib.0, s!("ADL2_New_QueryPMLogData_Get")),
        ) else {
            return Vec::new();
        };
        (
            std::mem::transmute::<FarProc, Adl2MainControlCreateFn>(c),
            std::mem::transmute::<FarProc, Adl2MainControlDestroyFn>(d),
            std::mem::transmute::<FarProc, Adl2AdapterNumberOfAdaptersGetFn>(n),
            std::mem::transmute::<FarProc, Adl2AdapterAdapterInfoGetFn>(a),
            std::mem::transmute::<FarProc, Adl2NewQueryPmLogDataGetFn>(p),
        )
    };

    let mut context: *mut c_void = std::ptr::null_mut();
    // SAFETY: Calling ADL2_Main_Control_Create with valid CRT allocator callback and out pointer.
    if unsafe { create(adl_crt_malloc, 1, &mut context) } != ADL_OK || context.is_null() {
        return Vec::new();
    }

    let session = Adl2Session {
        _lib: lib,
        context,
        destroy,
        num_adapters,
        adapter_info,
        query_pmlog,
    };

    let mut count: i32 = 0;
    // SAFETY: session.context is valid; count is a writable i32.
    if unsafe { (session.num_adapters)(session.context, &mut count) } != ADL_OK
        || count <= 0
        || (count as usize) > MAX_ADL_ADAPTERS
    {
        return Vec::new();
    }

    let total_bytes = (count as usize) * ADL_ADAPTER_INFO_SIZE;
    let Ok(total_i32) = i32::try_from(total_bytes) else {
        return Vec::new();
    };
    let mut info_buf = vec![0u8; total_bytes];
    // SAFETY: info_buf has exact size `total_bytes == total_i32`.
    if unsafe { (session.adapter_info)(session.context, info_buf.as_mut_ptr(), total_i32) }
        != ADL_OK
    {
        return Vec::new();
    }

    let mut seen_pci = HashSet::new();
    let mut pmlog_buf = vec![0u8; ADL_PMLOG_BUFFER_SIZE];
    let mut results = Vec::new();

    for i in 0..(count as usize) {
        let entry = &info_buf[i * ADL_ADAPTER_INFO_SIZE..(i + 1) * ADL_ADAPTER_INFO_SIZE];
        let Some(adapter_idx) = read_i32_le(entry, 4) else {
            continue;
        };
        let bus = read_i32_le(entry, 264).unwrap_or(-1);
        let device = read_i32_le(entry, 268).unwrap_or(-1);
        let function = read_i32_le(entry, 272).unwrap_or(-1);
        let udid = read_cstr_trimmed(entry, 8, 256);
        let name = read_cstr_trimmed(entry, 280, 256);
        let pnp = read_cstr_trimmed(entry, 1312, 256);

        let ids_upper = format!("{pnp} {udid}").to_ascii_uppercase();
        if !ids_upper.contains("VEN_1002") {
            continue;
        }
        if !seen_pci.insert((bus, device, function)) {
            continue;
        }

        pmlog_buf.fill(0);
        pmlog_buf[..4].copy_from_slice(&ADL_PMLOG_STRUCT_SIZE.to_le_bytes());
        // SAFETY: pmlog_buf is 16 KiB (>= ADLPMLogDataOutput) with iSize header populated.
        let rc =
            unsafe { (session.query_pmlog)(session.context, adapter_idx, pmlog_buf.as_mut_ptr()) };
        if rc != ADL_OK {
            continue;
        }
        let Some(sensors) = parse_adl_pmlog_buffer(&pmlog_buf) else {
            continue;
        };

        let temp_edge =
            pmlog_value(&sensors, ADL_PMLOG_TEMPERATURE_EDGE).filter(|&v| (-40..=150).contains(&v));
        let temp_hotspot = pmlog_value(&sensors, ADL_PMLOG_TEMPERATURE_HOTSPOT)
            .filter(|&v| (-40..=150).contains(&v));
        let power_w = pmlog_value(&sensors, ADL_PMLOG_BOARD_POWER)
            .filter(|&v| v > 0)
            .or_else(|| pmlog_value(&sensors, ADL_PMLOG_ASIC_POWER).filter(|&v| v > 0));
        let power_mw = power_w.and_then(|w| u32::try_from(w).ok()?.checked_mul(1_000));
        let gfx_clock_mhz =
            pmlog_value(&sensors, ADL_PMLOG_CLK_GFXCLK).and_then(|v| (v > 0).then_some(v as u32));
        let mem_clock_mhz =
            pmlog_value(&sensors, ADL_PMLOG_CLK_MEMCLK).and_then(|v| (v > 0).then_some(v as u32));
        let fan_rpm =
            pmlog_value(&sensors, ADL_PMLOG_FAN_RPM).and_then(|v| (v >= 0).then_some(v as u32));
        let fan_percent = pmlog_value(&sensors, ADL_PMLOG_FAN_PERCENTAGE)
            .and_then(|v| (0..=100).contains(&v).then_some(v as u8));
        let gpu_activity_percent = pmlog_value(&sensors, ADL_PMLOG_GFX_ACTIVITY)
            .and_then(|v| (0..=100).contains(&v).then_some(v as u8));

        results.push(VendorGpuSensorReading {
            vendor: GpuSensorVendor::AmdAdl2,
            adapter_index: adapter_idx.max(0) as u32,
            name: if name.is_empty() {
                "AMD Radeon".to_owned()
            } else {
                name
            },
            pci_bus: (bus >= 0).then_some(bus as u32),
            pci_device: (device >= 0).then_some(device as u32),
            pci_function: (function >= 0).then_some(function as u32),
            temperature_celsius: temp_edge.or(temp_hotspot),
            hotspot_celsius: temp_hotspot,
            gfx_clock_mhz,
            mem_clock_mhz,
            power_mw,
            fan_rpm,
            fan_percent,
            gpu_activity_percent,
        });
    }

    results
}

// --- Dynamic Intel IGCL (`ControlLib.dll`) GPU Sensor Reader ---

#[repr(C)]
struct CtlInitArgs {
    size: u32,
    version: u8,
    app_version: u32,
    flags: u32,
    supported_version: u32,
    application_uid: [u8; 16],
}

type CtlInitFn =
    unsafe extern "C" fn(init_desc: *mut CtlInitArgs, api_handle: *mut *mut c_void) -> i32;
type CtlCloseFn = unsafe extern "C" fn(api_handle: *mut c_void) -> i32;
type CtlEnumerateDevicesFn = unsafe extern "C" fn(
    api_handle: *mut c_void,
    count: *mut u32,
    devices: *mut *mut c_void,
) -> i32;
type CtlEnumHandlesFn =
    unsafe extern "C" fn(device: *mut c_void, count: *mut u32, handles: *mut *mut c_void) -> i32;
type CtlTempGetStateFn = unsafe extern "C" fn(temp_handle: *mut c_void, temp_c: *mut f64) -> i32;
type CtlFanGetStateFn =
    unsafe extern "C" fn(fan_handle: *mut c_void, units: i32, speed: *mut i32) -> i32;

struct IgclSession {
    _lib: OwnedLibrary,
    api_handle: *mut c_void,
    close_fn: CtlCloseFn,
}

impl Drop for IgclSession {
    fn drop(&mut self) {
        if !self.api_handle.is_null() {
            // SAFETY: self.api_handle was initialized by ctlInit; close before unloading DLL.
            let _ = unsafe { (self.close_fn)(self.api_handle) };
        }
    }
}

/// Queries Intel Arc / Iris GPU hardware sensors dynamically via `ControlLib.dll` (IGCL).
/// Returns an empty list if no Intel IGCL driver library or GPU is present.
pub fn query_intel_igcl_sensors() -> Vec<VendorGpuSensorReading> {
    // SAFETY: LOAD_LIBRARY_SEARCH_SYSTEM32 loads only the system-installed Intel ControlLib.dll.
    let Ok(hmod) =
        (unsafe { LoadLibraryExW(w!("ControlLib.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) })
    else {
        return Vec::new();
    };
    let lib = OwnedLibrary(hmod);

    // SAFETY: Resolving standard C exports from Intel ControlLib.dll.
    let (init_fn, close_fn, enum_devices, enum_temps, temp_get, enum_fans, fan_get) = unsafe {
        let (Some(i), Some(c), Some(ed)) = (
            GetProcAddress(lib.0, s!("ctlInit")),
            GetProcAddress(lib.0, s!("ctlClose")),
            GetProcAddress(lib.0, s!("ctlEnumerateDevices")),
        ) else {
            return Vec::new();
        };
        let et: Option<CtlEnumHandlesFn> =
            GetProcAddress(lib.0, s!("ctlEnumTemperatureSensors")).map(|f| std::mem::transmute(f));
        let tg: Option<CtlTempGetStateFn> =
            GetProcAddress(lib.0, s!("ctlTemperatureGetState")).map(|f| std::mem::transmute(f));
        let ef: Option<CtlEnumHandlesFn> =
            GetProcAddress(lib.0, s!("ctlEnumFans")).map(|f| std::mem::transmute(f));
        let fg: Option<CtlFanGetStateFn> =
            GetProcAddress(lib.0, s!("ctlFanGetState")).map(|f| std::mem::transmute(f));
        (
            std::mem::transmute::<FarProc, CtlInitFn>(i),
            std::mem::transmute::<FarProc, CtlCloseFn>(c),
            std::mem::transmute::<FarProc, CtlEnumerateDevicesFn>(ed),
            et,
            tg,
            ef,
            fg,
        )
    };

    let mut init_args = CtlInitArgs {
        size: size_of::<CtlInitArgs>() as u32,
        version: 0,
        app_version: (1u32 << 16) | 1u32,
        flags: CTL_INIT_FLAG_USE_LEVEL_ZERO,
        supported_version: 0,
        application_uid: [0u8; 16],
    };
    let mut api_handle: *mut c_void = std::ptr::null_mut();
    // SAFETY: init_args matches ctl_init_args_t ABI; api_handle is writable out-pointer.
    if unsafe { init_fn(&mut init_args, &mut api_handle) } != CTL_RESULT_SUCCESS
        || api_handle.is_null()
    {
        return Vec::new();
    }
    let session = IgclSession {
        _lib: lib,
        api_handle,
        close_fn,
    };

    let mut dev_count: u32 = 0;
    // SAFETY: Querying device count with null output array per IGCL contract.
    if unsafe { enum_devices(session.api_handle, &mut dev_count, std::ptr::null_mut()) }
        != CTL_RESULT_SUCCESS
        || dev_count == 0
    {
        return Vec::new();
    }
    let capped_devs = (dev_count as usize).min(MAX_IGCL_DEVICES);
    let mut devices = vec![std::ptr::null_mut::<c_void>(); capped_devs];
    let mut req_count = capped_devs as u32;
    // SAFETY: devices buffer has capacity `req_count`.
    if unsafe { enum_devices(session.api_handle, &mut req_count, devices.as_mut_ptr()) }
        != CTL_RESULT_SUCCESS
    {
        return Vec::new();
    }
    devices.truncate((req_count as usize).min(capped_devs));

    let mut results = Vec::new();
    for (idx, &dev) in devices.iter().enumerate() {
        if dev.is_null() {
            continue;
        }
        let mut max_temp: Option<i32> = None;
        if let (Some(et), Some(tg)) = (enum_temps, temp_get) {
            let mut t_count = 0u32;
            // SAFETY: Querying temperature sensor handle count for valid IGCL device.
            if unsafe { et(dev, &mut t_count, std::ptr::null_mut()) } == CTL_RESULT_SUCCESS
                && t_count > 0
            {
                let cap = (t_count as usize).min(MAX_IGCL_SENSORS_PER_DEVICE);
                let mut handles = vec![std::ptr::null_mut::<c_void>(); cap];
                let mut req = cap as u32;
                // SAFETY: handles has length `req`.
                if unsafe { et(dev, &mut req, handles.as_mut_ptr()) } == CTL_RESULT_SUCCESS {
                    for &th in handles.iter().take((req as usize).min(cap)) {
                        if th.is_null() {
                            continue;
                        }
                        let mut temp_c = 0.0f64;
                        // SAFETY: th is a valid IGCL temperature sensor handle.
                        if unsafe { tg(th, &mut temp_c) } == CTL_RESULT_SUCCESS
                            && temp_c.is_finite()
                            && (-40.0..=150.0).contains(&temp_c)
                        {
                            let rounded = temp_c.round() as i32;
                            max_temp = Some(max_temp.map_or(rounded, |cur| cur.max(rounded)));
                        }
                    }
                }
            }
        }

        let mut fan_rpm: Option<u32> = None;
        let mut fan_percent: Option<u8> = None;
        if let (Some(ef), Some(fg)) = (enum_fans, fan_get) {
            let mut f_count = 0u32;
            // SAFETY: Querying fan handle count for valid IGCL device.
            if unsafe { ef(dev, &mut f_count, std::ptr::null_mut()) } == CTL_RESULT_SUCCESS
                && f_count > 0
            {
                let cap = (f_count as usize).min(MAX_IGCL_SENSORS_PER_DEVICE);
                let mut handles = vec![std::ptr::null_mut::<c_void>(); cap];
                let mut req = cap as u32;
                // SAFETY: handles has length `req`.
                if unsafe { ef(dev, &mut req, handles.as_mut_ptr()) } == CTL_RESULT_SUCCESS {
                    for &fh in handles.iter().take((req as usize).min(cap)) {
                        if fh.is_null() {
                            continue;
                        }
                        if fan_rpm.is_none() {
                            let mut rpm = 0i32;
                            // SAFETY: fh is a valid IGCL fan handle.
                            if unsafe { fg(fh, CTL_FAN_SPEED_UNITS_RPM, &mut rpm) }
                                == CTL_RESULT_SUCCESS
                                && rpm >= 0
                            {
                                fan_rpm = Some(rpm as u32);
                            }
                        }
                        if fan_percent.is_none() {
                            let mut pct = 0i32;
                            // SAFETY: fh is a valid IGCL fan handle.
                            if unsafe { fg(fh, CTL_FAN_SPEED_UNITS_PERCENT, &mut pct) }
                                == CTL_RESULT_SUCCESS
                                && (0..=100).contains(&pct)
                            {
                                fan_percent = Some(pct as u8);
                            }
                        }
                    }
                }
            }
        }

        if max_temp.is_some() || fan_rpm.is_some() || fan_percent.is_some() {
            results.push(VendorGpuSensorReading {
                vendor: GpuSensorVendor::IntelIgcl,
                adapter_index: idx as u32,
                name: format!("Intel GPU #{idx}"),
                pci_bus: None,
                pci_device: None,
                pci_function: None,
                temperature_celsius: max_temp,
                hotspot_celsius: None,
                gfx_clock_mhz: None,
                mem_clock_mhz: None,
                power_mw: None,
                fan_rpm,
                fan_percent,
                gpu_activity_percent: None,
            });
        }
    }

    results
}

/// Runs the complete zero-driver hardware sensor probe:
/// optional third-party signed PawnIO status + AMD ADL2 + Intel IGCL GPU telemetry.
pub fn query_hardware_sensors() -> HardwareSensorSnapshot {
    let pawnio = probe_pawnio_status();
    let mut vendor_gpus = query_amd_adl2_sensors();
    vendor_gpus.extend(query_intel_igcl_sensors());
    vendor_gpus.truncate(MAX_VENDOR_GPUS);
    HardwareSensorSnapshot {
        pawnio,
        vendor_gpus,
    }
}

// --- Official Signed PawnIO Auto-Download & Verification ---

/// Official signed PawnIO release version downloaded by Velt+ on user request.
pub const PAWNIO_RELEASE_VERSION: &str = "2.2.0";
/// Official GitHub Release download URL for the universal (x64/ARM64) PawnIO installer.
pub const PAWNIO_SETUP_URL: &str =
    "https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe";
/// Expected lowercase SHA-256 digest of official `PawnIO_setup.exe` v2.2.0.
pub const PAWNIO_SETUP_SHA256: &str =
    "1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032";
/// Standard install path of PawnIO's official uninstaller.
pub const PAWNIO_UNINSTALLER_PATH: &str = r"C:\Program Files\PawnIO\uninstall.exe";

const MAX_PAWNIO_SETUP_BYTES: usize = 32 * 1024 * 1024;

/// Minimal FIPS 180-4 SHA-256 hasher (zero external crate dependencies).
struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bits: u64,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_bits: 0,
        }
    }

    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        let (chunks, _) = block.as_chunks::<4>();
        for (slot, &chunk) in w[..16].iter_mut().zip(chunks.iter()) {
            *slot = u32::from_be_bytes(chunk);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for (&k_i, &w_i) in Self::K.iter().zip(w.iter()) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k_i)
                .wrapping_add(w_i);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((data.len() as u64) * 8);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                Self::compress(&mut self.state, &block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            Self::compress(&mut self.state, &block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize_hex(mut self) -> String {
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..64] {
                *b = 0;
            }
            let block = self.buf;
            Self::compress(&mut self.state, &block);
            self.buf_len = 0;
        }
        for b in &mut self.buf[self.buf_len..56] {
            *b = 0;
        }
        self.buf[56..64].copy_from_slice(&self.total_bits.to_be_bytes());
        let block = self.buf;
        Self::compress(&mut self.state, &block);

        let mut out = String::with_capacity(64);
        for word in self.state {
            use std::fmt::Write as _;
            let _ = write!(out, "{word:08x}");
        }
        out
    }
}

struct WinHttpHandleGuard(*mut c_void);

impl Drop for WinHttpHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Valid WinHTTP handle opened in download_verified_pawnio_setup.
            let _ = unsafe { windows::Win32::Networking::WinHttp::WinHttpCloseHandle(self.0) };
        }
    }
}

/// RAII guard holding an open read-only, write/delete-locked handle (`FILE_SHARE_READ` only)
/// to a SHA-256 and Authenticode-verified `PawnIO_setup.exe`.
///
/// Keeping this guard alive across elevated execution prevents same-user processes from
/// modifying, replacing, or deleting the verified installer between verification and launch.
pub struct VerifiedPawnIoInstaller {
    path: std::path::PathBuf,
    _lock_file: std::fs::File,
}

impl VerifiedPawnIoInstaller {
    /// Returns the filesystem path of the locked, verified installer executable.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn open_read_locked_and_verify_pawnio(path: &Path) -> Result<VerifiedPawnIoInstaller, CoreError> {
    use std::io::Read as _;
    use std::os::windows::fs::OpenOptionsExt as _;

    // FILE_SHARE_READ (0x1) only: allows ShellExecuteExW / UAC / OS loader to read & execute,
    // while denying concurrent write, truncate, rename, or delete until dropped.
    const FILE_SHARE_READ_ONLY: u32 = 1;

    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ_ONLY)
        .open(path)
        .map_err(|_| CoreError::Win32(ERROR_FILE_NOT_FOUND.0))?;

    let meta = file
        .metadata()
        .map_err(|_| CoreError::Win32(ERROR_INVALID_DATA.0))?;
    if meta.len() == 0 || meta.len() as usize > MAX_PAWNIO_SETUP_BYTES {
        return Err(CoreError::Win32(ERROR_INVALID_DATA.0));
    }

    let mut hasher = Sha256::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|_| CoreError::Win32(ERROR_INVALID_DATA.0))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize_hex();
    if !digest.eq_ignore_ascii_case(PAWNIO_SETUP_SHA256) {
        return Err(CoreError::Win32(ERROR_INVALID_DATA.0));
    }

    let path_str = path.to_string_lossy();
    let trust = verify_process_trust(&path_str, "PawnIO_setup.exe");
    if trust.status != SignatureStatus::Verified {
        return Err(CoreError::AccessDenied);
    }

    Ok(VerifiedPawnIoInstaller {
        path: path.to_path_buf(),
        _lock_file: file,
    })
}

fn is_allowed_pawnio_final_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host_port = rest.split('/').next().unwrap_or("");
    let host = host_port.split(':').next().unwrap_or("");
    host.eq_ignore_ascii_case("github.com")
        || host
            .to_ascii_lowercase()
            .ends_with(".githubusercontent.com")
}

fn create_unique_part_file(
    dest_path: &Path,
) -> Result<(std::path::PathBuf, std::fs::File), CoreError> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static PART_SEQ: AtomicU64 = AtomicU64::new(0);

    let parent = dest_path.parent().unwrap_or_else(|| Path::new("."));
    let pid = std::process::id();
    for _ in 0..32 {
        let seq = PART_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!("PawnIO_setup_{pid}_{seq}.part"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(f) => return Ok((candidate, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(CoreError::Win32(ERROR_ACCESS_DENIED.0)),
        }
    }
    Err(CoreError::Win32(ERROR_ACCESS_DENIED.0))
}

/// Downloads the official signed PawnIO v2.2.0 installer over HTTPS via WinHTTP,
/// verifies its pinned SHA-256 digest and Authenticode signature, and returns a
/// read-locked [`VerifiedPawnIoInstaller`] handle pinned at `dest_path`.
/// If `dest_path` already exists and passes read-locked verification, returns immediately.
pub fn download_verified_pawnio_setup(
    dest_path: &Path,
) -> Result<VerifiedPawnIoInstaller, CoreError> {
    use std::io::Write as _;
    use windows::Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY,
        WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP, WINHTTP_OPTION_URL,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpConnect, WinHttpOpen,
        WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpQueryOption,
        WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
        WinHttpSetTimeouts,
    };

    if dest_path.is_file()
        && let Ok(verified) = open_read_locked_and_verify_pawnio(dest_path)
    {
        return Ok(verified);
    }

    if let Some(parent) = dest_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let ua = HSTRING::from("VeltPlus/1.0");
    // SAFETY: Standard WinHTTP session open using system proxy configuration.
    let session_raw = unsafe {
        WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    };
    if session_raw.is_null() {
        return Err(CoreError::Win32(
            windows::core::Error::from_thread().code().0 as u32 & 0xFFFF,
        ));
    }
    let session = WinHttpHandleGuard(session_raw);
    // 15s resolve/connect, 30s send/receive timeouts.
    // SAFETY: `session.0` is the live session handle owned by `session`; failure is non-fatal.
    let _ = unsafe { WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, 30_000) };

    let host = HSTRING::from("github.com");
    // SAFETY: `session.0` is a valid session handle and `host` is a live NUL-terminated HSTRING.
    let conn_raw = unsafe { WinHttpConnect(session.0, PCWSTR(host.as_ptr()), 443, 0) };
    if conn_raw.is_null() {
        return Err(CoreError::Win32(
            windows::core::Error::from_thread().code().0 as u32 & 0xFFFF,
        ));
    }
    let conn = WinHttpHandleGuard(conn_raw);

    let verb = HSTRING::from("GET");
    let path_obj = HSTRING::from("/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe");
    // SAFETY: `conn.0` is live and `verb`/`path_obj` remain alive for the call.
    let req_raw = unsafe {
        WinHttpOpenRequest(
            conn.0,
            PCWSTR(verb.as_ptr()),
            PCWSTR(path_obj.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    };
    if req_raw.is_null() {
        return Err(CoreError::Win32(
            windows::core::Error::from_thread().code().0 as u32 & 0xFFFF,
        ));
    }
    let req = WinHttpHandleGuard(req_raw);

    // Strictly enforce HTTPS-only redirects (fail closed if the policy cannot be set).
    let redirect_policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
    let redirect_bytes = redirect_policy.to_ne_bytes();
    // SAFETY: `req.0` is live and `redirect_bytes` points to a 4-byte policy value.
    unsafe {
        WinHttpSetOption(
            Some(req.0.cast_const()),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&redirect_bytes),
        )
    }
    .map_err(|e| CoreError::Win32(e.code().0 as u32 & 0xFFFF))?;

    // SAFETY: `req.0` is a live request handle; no optional buffers are supplied.
    unsafe { WinHttpSendRequest(req.0, None, None, 0, 0, 0) }
        .map_err(|e| CoreError::Win32(e.code().0 as u32 & 0xFFFF))?;
    // SAFETY: `req.0` is live and a null overlapped pointer is accepted for synchronous mode.
    unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) }
        .map_err(|e| CoreError::Win32(e.code().0 as u32 & 0xFFFF))?;

    // Verify the final resolved URL remained HTTPS on an allowed GitHub host.
    let mut final_url_bytes = vec![0u8; 4096];
    let mut final_url_len = final_url_bytes.len() as u32;
    // SAFETY: `req.0` is live and `final_url_bytes`/`final_url_len` describe a
    // writable buffer of 4096 bytes with its exact capacity.
    unsafe {
        WinHttpQueryOption(
            req.0,
            WINHTTP_OPTION_URL,
            Some(final_url_bytes.as_mut_ptr().cast()),
            &mut final_url_len,
        )
    }
    .map_err(|e| CoreError::Win32(e.code().0 as u32 & 0xFFFF))?;
    let wide_len = (final_url_len as usize) / 2;
    let mut final_url_u16 = Vec::with_capacity(wide_len);
    let (url_pairs, _) = final_url_bytes[..wide_len * 2].as_chunks::<2>();
    for &pair in url_pairs {
        let code = u16::from_le_bytes(pair);
        if code == 0 {
            break;
        }
        final_url_u16.push(code);
    }
    let final_url = String::from_utf16_lossy(&final_url_u16);
    if !is_allowed_pawnio_final_url(&final_url) {
        return Err(CoreError::AccessDenied);
    }

    let mut status_code: u32 = 0;
    let mut status_size = size_of::<u32>() as u32;
    // SAFETY: `req.0` is live, `status_code` is a valid writable u32, and
    // `status_size` equals its byte size for the numeric header query.
    unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status_code as *mut u32).cast()),
            &mut status_size,
            std::ptr::null_mut(),
        )
    }
    .map_err(|e| CoreError::Win32(e.code().0 as u32 & 0xFFFF))?;
    if status_code != 200 {
        return Err(CoreError::Win32(status_code));
    }

    let (part_path, mut out_file) = create_unique_part_file(dest_path)?;
    let mut hasher = Sha256::new();
    let mut total_written: usize = 0;
    let mut chunk = [0u8; 16 * 1024];

    let download_res: Result<(), CoreError> = (|| {
        loop {
            let mut avail: u32 = 0;
            // SAFETY: `req.0` is live and `avail` is a valid writable u32 out-pointer.
            unsafe { WinHttpQueryDataAvailable(req.0, &mut avail) }
                .map_err(|e| CoreError::Win32(e.code().0 as u32 & 0xFFFF))?;
            if avail == 0 {
                break;
            }
            let mut remaining = avail as usize;
            while remaining > 0 {
                let to_read = remaining.min(chunk.len());
                let mut read_now: u32 = 0;
                // SAFETY: `req.0` is live and `chunk` is a writable buffer of
                // `to_read <= chunk.len()` bytes; `read_now` is writable.
                unsafe {
                    WinHttpReadData(
                        req.0,
                        chunk.as_mut_ptr().cast(),
                        to_read as u32,
                        &mut read_now,
                    )
                }
                .map_err(|e| CoreError::Win32(e.code().0 as u32 & 0xFFFF))?;
                if read_now == 0 {
                    break;
                }
                let n = read_now as usize;
                total_written = total_written.saturating_add(n);
                if total_written > MAX_PAWNIO_SETUP_BYTES {
                    return Err(CoreError::Win32(ERROR_INVALID_DATA.0));
                }
                out_file
                    .write_all(&chunk[..n])
                    .map_err(|_| CoreError::Win32(ERROR_ACCESS_DENIED.0))?;
                hasher.update(&chunk[..n]);
                remaining -= n;
            }
        }
        out_file
            .flush()
            .map_err(|_| CoreError::Win32(ERROR_ACCESS_DENIED.0))?;
        Ok(())
    })();
    drop(out_file);

    if let Err(err) = download_res {
        let _ = std::fs::remove_file(&part_path);
        return Err(err);
    }

    let digest = hasher.finalize_hex();
    if total_written == 0 || !digest.eq_ignore_ascii_case(PAWNIO_SETUP_SHA256) {
        let _ = std::fs::remove_file(&part_path);
        return Err(CoreError::Win32(ERROR_INVALID_DATA.0));
    }

    // Move into `dest_path` if free, otherwise keep the unique verified path, then immediately
    // open read-locked (`FILE_SHARE_READ` only) and re-verify SHA-256 + Authenticode under lock.
    let target_path = if std::fs::rename(&part_path, dest_path).is_ok() {
        dest_path.to_path_buf()
    } else {
        let _ = std::fs::remove_file(dest_path);
        if std::fs::rename(&part_path, dest_path).is_ok() {
            dest_path.to_path_buf()
        } else {
            part_path.clone()
        }
    };

    match open_read_locked_and_verify_pawnio(&target_path) {
        Ok(verified) => Ok(verified),
        Err(err) => {
            if target_path == part_path {
                let _ = std::fs::remove_file(&part_path);
            }
            Err(err)
        }
    }
}

/// Returns the verified path to PawnIO's official uninstaller if present and Authenticode-signed.
pub fn pawnio_uninstaller_path() -> Option<std::path::PathBuf> {
    let p = Path::new(PAWNIO_UNINSTALLER_PATH);
    if !p.is_file() {
        return None;
    }
    let trust = verify_process_trust(PAWNIO_UNINSTALLER_PATH, "uninstall.exe");
    (trust.status == SignatureStatus::Verified).then(|| p.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctl_init_args_matches_igcl_abi_size() {
        // uint32_t Size (4) + uint8_t Version (1) + 3 pad + 3*u32 (12) + GUID (16) = 36 bytes.
        assert_eq!(size_of::<CtlInitArgs>(), 36);
    }

    #[test]
    fn adl_pmlog_parser_extracts_supported_sensors_only() {
        let mut buf = vec![0u8; ADL_PMLOG_BUFFER_SIZE];
        buf[..4].copy_from_slice(&ADL_PMLOG_STRUCT_SIZE.to_le_bytes());

        // Set Edge temp = 64 C
        let edge_off = 4 + ADL_PMLOG_TEMPERATURE_EDGE * 8;
        buf[edge_off..edge_off + 4].copy_from_slice(&1i32.to_le_bytes());
        buf[edge_off + 4..edge_off + 8].copy_from_slice(&64i32.to_le_bytes());

        // Set Hotspot temp = 79 C
        let hot_off = 4 + ADL_PMLOG_TEMPERATURE_HOTSPOT * 8;
        buf[hot_off..hot_off + 4].copy_from_slice(&1i32.to_le_bytes());
        buf[hot_off + 4..hot_off + 8].copy_from_slice(&79i32.to_le_bytes());

        // Set Fan RPM unsupported (0) with bogus value
        let fan_off = 4 + ADL_PMLOG_FAN_RPM * 8;
        buf[fan_off..fan_off + 4].copy_from_slice(&0i32.to_le_bytes());
        buf[fan_off + 4..fan_off + 8].copy_from_slice(&9999i32.to_le_bytes());

        let parsed = parse_adl_pmlog_buffer(&buf).unwrap();
        assert_eq!(pmlog_value(&parsed, ADL_PMLOG_TEMPERATURE_EDGE), Some(64));
        assert_eq!(
            pmlog_value(&parsed, ADL_PMLOG_TEMPERATURE_HOTSPOT),
            Some(79)
        );
        assert_eq!(pmlog_value(&parsed, ADL_PMLOG_FAN_RPM), None);
    }

    #[test]
    fn vendor_wire_codes_round_trip() {
        for v in [GpuSensorVendor::AmdAdl2, GpuSensorVendor::IntelIgcl] {
            assert_eq!(GpuSensorVendor::from_wire_code(v.wire_code()), Some(v));
        }
        assert_eq!(GpuSensorVendor::from_wire_code(0), None);
        assert_eq!(GpuSensorVendor::from_wire_code(99), None);
    }

    #[test]
    fn gpu_sensor_summary_matches_primary_vendor_by_pci_and_preserves_nvml_telemetry() {
        let nvml_adapter = crate::GpuAdapterSample {
            luid: 1,
            name: "NVIDIA RTX".to_owned(),
            vendor_id: 0x10DE,
            temp_celsius: Some(52),
            power_watts: Some(41.5),
            core_clock_mhz: Some(2100),
            ..Default::default()
        };
        let amd_igpu = VendorGpuSensorReading {
            vendor: GpuSensorVendor::AmdAdl2,
            adapter_index: 0,
            name: "AMD iGPU".to_owned(),
            pci_bus: Some(3),
            pci_device: Some(0),
            pci_function: Some(0),
            temperature_celsius: Some(71),
            hotspot_celsius: None,
            gfx_clock_mhz: Some(800),
            mem_clock_mhz: None,
            power_mw: Some(15_000),
            fan_rpm: None,
            fan_percent: None,
            gpu_activity_percent: None,
        };
        let summary =
            GpuSensorSummary::resolve(Some(&nvml_adapter), std::slice::from_ref(&amd_igpu));
        assert_eq!(summary.temperature_celsius, Some(52));
        assert_eq!(summary.power_watts, Some(41.5));
        assert_eq!(summary.gfx_clock_mhz, Some(2100));
        assert!(
            matching_vendor_gpu_for_adapter(&nvml_adapter, std::slice::from_ref(&amd_igpu))
                .is_none()
        );

        let hybrid_adapter = crate::GpuAdapterSample {
            luid: 2,
            name: "AMD Radeon".to_owned(),
            vendor_id: 0x1002,
            pci_bus: Some(3),
            pci_device: Some(0),
            pci_function: Some(0),
            ..Default::default()
        };
        let hybrid = GpuSensorSummary::resolve(Some(&hybrid_adapter), &[amd_igpu]);
        assert_eq!(hybrid.temperature_celsius, Some(71));
        assert_eq!(hybrid.power_watts, Some(15.0));
        assert_eq!(hybrid.gfx_clock_mhz, Some(800));
    }

    #[test]
    fn gpu_sensor_summary_picks_intel_vendor_without_pci_metadata() {
        let adapter = crate::GpuAdapterSample {
            luid: 3,
            name: "Intel Arc".to_owned(),
            vendor_id: 0x8086,
            ..Default::default()
        };
        let intel = VendorGpuSensorReading {
            vendor: GpuSensorVendor::IntelIgcl,
            adapter_index: 0,
            name: "Intel GPU #0".to_owned(),
            pci_bus: None,
            pci_device: None,
            pci_function: None,
            temperature_celsius: Some(63),
            hotspot_celsius: None,
            gfx_clock_mhz: None,
            mem_clock_mhz: None,
            power_mw: None,
            fan_rpm: Some(1800),
            fan_percent: Some(35),
            gpu_activity_percent: None,
        };
        let summary = GpuSensorSummary::resolve(Some(&adapter), &[intel]);
        assert_eq!(summary.temperature_celsius, Some(63));
        assert_eq!(summary.fan_rpm, Some(1800));
        assert_eq!(summary.fan_percent, Some(35));
    }

    #[test]
    fn live_hardware_sensor_probe_never_panics() {
        let snap = query_hardware_sensors();
        assert!(!snap.pawnio.detail.is_empty());
    }

    #[test]
    fn sha256_matches_nist_test_vectors() {
        let empty = Sha256::new().finalize_hex();
        assert_eq!(
            empty,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let mut h = Sha256::new();
        h.update(b"abc");
        assert_eq!(
            h.finalize_hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn pawnio_final_url_allowlist_blocks_downgrade_and_foreign_hosts() {
        assert!(is_allowed_pawnio_final_url(
            "https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe"
        ));
        assert!(is_allowed_pawnio_final_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123"
        ));
        assert!(!is_allowed_pawnio_final_url(
            "http://objects.githubusercontent.com/github-production-release-asset/123"
        ));
        assert!(!is_allowed_pawnio_final_url(
            "https://objects.githubusercontent.com.evil.example/PawnIO_setup.exe"
        ));
    }
}
