//! Dynamic AMD ADLX (`amdadlx64.dll`) GPU sensor telemetry reader.
//!
//! Uses pure-Rust C ABI VTable bindings against the system-installed AMD driver
//! library (`amdadlx64.dll`) with zero external crate or runtime dependencies.

use std::ffi::{CStr, c_char, c_void};
use std::ptr;

use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{PCSTR, PCWSTR, w};

use crate::gpu::{GpuAdapterInfo, GpuSensorTelemetry, normalize_gpu_name};

pub(crate) const AMD_VENDOR_ID: u32 = 0x1002;
const ADLX_OK: i32 = 0;

// ---------------------------------------------------------------------------
// ADLX C ABI exported function signatures (`ADLX_CDECL_CALL` = `extern "C"`)
// ---------------------------------------------------------------------------

type AdlxQueryFullVersionFn = unsafe extern "C" fn(full_version: *mut u64) -> i32;
type AdlxInitializeFn = unsafe extern "C" fn(version: u64, pp_system: *mut *mut IAdlxSystem) -> i32;
type AdlxInitialize2Fn = unsafe extern "C" fn(
    version: u64,
    pp_system: *mut *mut IAdlxSystem,
    pp_adl_mapping: *mut *mut IAdlMapping,
) -> i32;
type AdlxTerminateFn = unsafe extern "C" fn() -> i32;

// ---------------------------------------------------------------------------
// ADLX COM-like C VTable definitions (`ADLX_STD_CALL` = `extern "system"`)
// ---------------------------------------------------------------------------

#[repr(C)]
struct IAdlxSystem {
    vtbl: *const IAdlxSystemVtbl,
}

#[repr(C)]
struct IAdlxSystemVtbl {
    get_hybrid_graphics_type: *const c_void,
    get_gpus:
        unsafe extern "system" fn(this: *mut IAdlxSystem, pp_gpus: *mut *mut IAdlxGpuList) -> i32,
    query_interface: *const c_void,
    get_displays_services: *const c_void,
    get_desktops_services: *const c_void,
    get_gpus_changed_handling: *const c_void,
    enable_log: *const c_void,
    get_3d_settings_services: *const c_void,
    get_gpu_tuning_services: unsafe extern "system" fn(
        this: *mut IAdlxSystem,
        pp_gpu_tuning_services: *mut *mut IAdlxGpuTuningServices,
    ) -> i32,
    get_performance_monitoring_services: unsafe extern "system" fn(
        this: *mut IAdlxSystem,
        pp_perf: *mut *mut IAdlxPerformanceMonitoringServices,
    ) -> i32,
    total_system_ram: *const c_void,
    get_i2c: *const c_void,
}

#[repr(C)]
struct IAdlMapping {
    vtbl: *const IAdlMappingVtbl,
}

#[repr(C)]
struct IAdlMappingVtbl {
    get_adlx_gpu_from_bdf: *const c_void,
    get_adlx_gpu_from_adl_adapter_index: *const c_void,
    bdf_from_adlx_gpu: unsafe extern "system" fn(
        this: *mut IAdlMapping,
        gpu: *mut IAdlxGpu,
        bus: *mut i32,
        device: *mut i32,
        function: *mut i32,
    ) -> i32,
    adl_adapter_index_from_adlx_gpu: *const c_void,
    get_adlx_display_from_adl_ids: *const c_void,
    adl_ids_from_adlx_display: *const c_void,
    get_adlx_desktop_from_adl_ids: *const c_void,
    adl_ids_from_adlx_desktop: *const c_void,
}

#[repr(C)]
struct IAdlxGpuList {
    vtbl: *const IAdlxGpuListVtbl,
}

#[repr(C)]
struct IAdlxGpuListVtbl {
    acquire: unsafe extern "system" fn(this: *mut IAdlxGpuList) -> i32,
    release: unsafe extern "system" fn(this: *mut IAdlxGpuList) -> i32,
    query_interface: *const c_void,
    size: unsafe extern "system" fn(this: *mut IAdlxGpuList) -> u32,
    empty: unsafe extern "system" fn(this: *mut IAdlxGpuList) -> u8,
    begin: unsafe extern "system" fn(this: *mut IAdlxGpuList) -> u32,
    end: unsafe extern "system" fn(this: *mut IAdlxGpuList) -> u32,
    at: *const c_void,
    clear: *const c_void,
    remove_back: *const c_void,
    add_back: *const c_void,
    at_gpu_list: unsafe extern "system" fn(
        this: *mut IAdlxGpuList,
        location: u32,
        pp_item: *mut *mut IAdlxGpu,
    ) -> i32,
    add_back_gpu_list: *const c_void,
}

#[repr(C)]
struct IAdlxGpu {
    vtbl: *const IAdlxGpuVtbl,
}

#[repr(C)]
struct IAdlxGpuVtbl {
    acquire: unsafe extern "system" fn(this: *mut IAdlxGpu) -> i32,
    release: unsafe extern "system" fn(this: *mut IAdlxGpu) -> i32,
    query_interface: *const c_void,
    vendor_id: *const c_void,
    asic_family_type: *const c_void,
    gpu_type: *const c_void,
    is_external: *const c_void,
    name: unsafe extern "system" fn(this: *mut IAdlxGpu, gpu_name: *mut *const c_char) -> i32,
    driver_path: *const c_void,
    pnp_string: *const c_void,
    has_desktops: *const c_void,
    total_vram: *const c_void,
    vram_type: *const c_void,
    bios_info: *const c_void,
    device_id: *const c_void,
    revision_id: *const c_void,
    sub_system_id: *const c_void,
    sub_system_vendor_id: *const c_void,
    unique_id: unsafe extern "system" fn(this: *mut IAdlxGpu, unique_id: *mut i32) -> i32,
}

#[repr(C)]
struct IAdlxPerformanceMonitoringServices {
    vtbl: *const IAdlxPerformanceMonitoringServicesVtbl,
}

#[repr(C)]
struct IAdlxPerformanceMonitoringServicesVtbl {
    acquire: unsafe extern "system" fn(this: *mut IAdlxPerformanceMonitoringServices) -> i32,
    release: unsafe extern "system" fn(this: *mut IAdlxPerformanceMonitoringServices) -> i32,
    query_interface: *const c_void,
    get_sampling_interval_range: *const c_void,
    set_sampling_interval: *const c_void,
    get_sampling_interval: *const c_void,
    get_max_performance_metrics_history_size_range: *const c_void,
    set_max_performance_metrics_history_size: *const c_void,
    get_max_performance_metrics_history_size: *const c_void,
    clear_performance_metrics_history: *const c_void,
    get_current_performance_metrics_history_size: *const c_void,
    start_performance_metrics_tracking: *const c_void,
    stop_performance_metrics_tracking: *const c_void,
    get_all_metrics_history: *const c_void,
    get_gpu_metrics_history: *const c_void,
    get_system_metrics_history: *const c_void,
    get_fps_history: *const c_void,
    get_current_all_metrics: *const c_void,
    get_current_gpu_metrics: unsafe extern "system" fn(
        this: *mut IAdlxPerformanceMonitoringServices,
        gpu: *mut IAdlxGpu,
        pp_metrics: *mut *mut IAdlxGpuMetrics,
    ) -> i32,
    get_current_system_metrics: *const c_void,
    get_current_fps: *const c_void,
    get_supported_gpu_metrics: unsafe extern "system" fn(
        this: *mut IAdlxPerformanceMonitoringServices,
        gpu: *mut IAdlxGpu,
        pp_metrics_supported: *mut *mut IAdlxGpuMetricsSupport,
    ) -> i32,
    get_supported_system_metrics: *const c_void,
}

#[repr(C)]
struct IAdlxGpuMetricsSupport {
    vtbl: *const IAdlxGpuMetricsSupportVtbl,
}

#[repr(C)]
struct IAdlxGpuMetricsSupportVtbl {
    acquire: unsafe extern "system" fn(this: *mut IAdlxGpuMetricsSupport) -> i32,
    release: unsafe extern "system" fn(this: *mut IAdlxGpuMetricsSupport) -> i32,
    query_interface: *const c_void,
    is_supported_gpu_usage: *const c_void,
    is_supported_gpu_clock_speed: *const c_void,
    is_supported_gpu_vram_clock_speed: *const c_void,
    is_supported_gpu_temperature: *const c_void,
    is_supported_gpu_hotspot_temperature: *const c_void,
    is_supported_gpu_power: *const c_void,
    is_supported_gpu_total_board_power: *const c_void,
    is_supported_gpu_fan_speed: *const c_void,
    is_supported_gpu_vram: *const c_void,
    is_supported_gpu_voltage: *const c_void,
    get_gpu_usage_range: *const c_void,
    get_gpu_clock_speed_range: unsafe extern "system" fn(
        this: *mut IAdlxGpuMetricsSupport,
        min_value: *mut i32,
        max_value: *mut i32,
    ) -> i32,
    get_gpu_vram_clock_speed_range: *const c_void,
    get_gpu_temperature_range: unsafe extern "system" fn(
        this: *mut IAdlxGpuMetricsSupport,
        min_value: *mut i32,
        max_value: *mut i32,
    ) -> i32,
    get_gpu_hotspot_temperature_range: unsafe extern "system" fn(
        this: *mut IAdlxGpuMetricsSupport,
        min_value: *mut i32,
        max_value: *mut i32,
    ) -> i32,
    get_gpu_power_range: unsafe extern "system" fn(
        this: *mut IAdlxGpuMetricsSupport,
        min_value: *mut i32,
        max_value: *mut i32,
    ) -> i32,
    get_gpu_fan_speed_range: *const c_void,
    get_gpu_vram_range: *const c_void,
    get_gpu_voltage_range: *const c_void,
    get_gpu_total_board_power_range: unsafe extern "system" fn(
        this: *mut IAdlxGpuMetricsSupport,
        min_value: *mut i32,
        max_value: *mut i32,
    ) -> i32,
    get_gpu_intake_temperature_range: *const c_void,
    is_supported_gpu_intake_temperature: *const c_void,
}

#[repr(C)]
struct IAdlxGpuMetrics {
    vtbl: *const IAdlxGpuMetricsVtbl,
}

#[repr(C)]
struct IAdlxGpuMetricsVtbl {
    acquire: unsafe extern "system" fn(this: *mut IAdlxGpuMetrics) -> i32,
    release: unsafe extern "system" fn(this: *mut IAdlxGpuMetrics) -> i32,
    query_interface: *const c_void,
    time_stamp: *const c_void,
    gpu_usage: *const c_void,
    gpu_clock_speed: unsafe extern "system" fn(this: *mut IAdlxGpuMetrics, data: *mut i32) -> i32,
    gpu_vram_clock_speed:
        unsafe extern "system" fn(this: *mut IAdlxGpuMetrics, data: *mut i32) -> i32,
    gpu_temperature: unsafe extern "system" fn(this: *mut IAdlxGpuMetrics, data: *mut f64) -> i32,
    gpu_hotspot_temperature:
        unsafe extern "system" fn(this: *mut IAdlxGpuMetrics, data: *mut f64) -> i32,
    gpu_power: unsafe extern "system" fn(this: *mut IAdlxGpuMetrics, data: *mut f64) -> i32,
    gpu_total_board_power:
        unsafe extern "system" fn(this: *mut IAdlxGpuMetrics, data: *mut f64) -> i32,
    gpu_fan_speed: *const c_void,
    gpu_vram: *const c_void,
    gpu_voltage: *const c_void,
    gpu_intake_temperature: *const c_void,
}

#[repr(C)]
struct AdlxIntRange {
    min_value: i32,
    max_value: i32,
    step: i32,
}

#[repr(C)]
struct IAdlxInterface {
    vtbl: *const IAdlxInterfaceVtbl,
}

#[repr(C)]
struct IAdlxInterfaceVtbl {
    acquire: unsafe extern "system" fn(this: *mut IAdlxInterface) -> i32,
    release: unsafe extern "system" fn(this: *mut IAdlxInterface) -> i32,
    query_interface: unsafe extern "system" fn(
        this: *mut IAdlxInterface,
        interface_id: PCWSTR,
        pp_interface: *mut *mut c_void,
    ) -> i32,
}

#[repr(C)]
struct IAdlxGpuTuningServices {
    vtbl: *const IAdlxGpuTuningServicesVtbl,
}

#[repr(C)]
struct IAdlxGpuTuningServicesVtbl {
    acquire: unsafe extern "system" fn(this: *mut IAdlxGpuTuningServices) -> i32,
    release: unsafe extern "system" fn(this: *mut IAdlxGpuTuningServices) -> i32,
    query_interface: *const c_void,
    get_gpu_tuning_changed_handling: *const c_void,
    is_at_factory: *const c_void,
    reset_to_factory: *const c_void,
    is_supported_auto_tuning: *const c_void,
    is_supported_preset_tuning: *const c_void,
    is_supported_manual_gfx_tuning: unsafe extern "system" fn(
        this: *mut IAdlxGpuTuningServices,
        gpu: *mut IAdlxGpu,
        supported: *mut u8,
    ) -> i32,
    is_supported_manual_vram_tuning: *const c_void,
    is_supported_manual_fan_tuning: *const c_void,
    is_supported_manual_power_tuning: *const c_void,
    get_auto_tuning: *const c_void,
    get_preset_tuning: *const c_void,
    get_manual_gfx_tuning: unsafe extern "system" fn(
        this: *mut IAdlxGpuTuningServices,
        gpu: *mut IAdlxGpu,
        pp_manual_gfx_tuning: *mut *mut IAdlxInterface,
    ) -> i32,
    get_manual_vram_tuning: *const c_void,
    get_manual_fan_tuning: *const c_void,
    get_manual_power_tuning: *const c_void,
}

#[repr(C)]
struct IAdlxManualGraphicsTuning2 {
    vtbl: *const IAdlxManualGraphicsTuning2Vtbl,
}

#[repr(C)]
struct IAdlxManualGraphicsTuning2Vtbl {
    acquire: unsafe extern "system" fn(this: *mut IAdlxManualGraphicsTuning2) -> i32,
    release: unsafe extern "system" fn(this: *mut IAdlxManualGraphicsTuning2) -> i32,
    query_interface: *const c_void,
    get_gpu_min_frequency_range: *const c_void,
    get_gpu_min_frequency: *const c_void,
    set_gpu_min_frequency: *const c_void,
    get_gpu_max_frequency_range: unsafe extern "system" fn(
        this: *mut IAdlxManualGraphicsTuning2,
        tuning_range: *mut AdlxIntRange,
    ) -> i32,
    get_gpu_max_frequency:
        unsafe extern "system" fn(this: *mut IAdlxManualGraphicsTuning2, max_freq: *mut i32) -> i32,
    set_gpu_max_frequency: *const c_void,
}

// ---------------------------------------------------------------------------
// AdlxDevice & AdlxReader
// ---------------------------------------------------------------------------

pub(crate) struct AdlxDevice {
    handle: *mut IAdlxGpu,
    pub(crate) name: String,
    pub(crate) pci_bdf: Option<(u32, u32, u32)>,
    max_temp_celsius: Option<u32>,
    max_core_clock_mhz: Option<u32>,
    power_limit_watts: Option<f32>,
}

pub(crate) struct AdlxReader {
    lib: HMODULE,
    terminate_fn: AdlxTerminateFn,
    perf_services: *mut IAdlxPerformanceMonitoringServices,
    pub(crate) devices: Vec<AdlxDevice>,
}

// SAFETY: ADLX handles are only accessed by the single SystemCollector owner thread.
unsafe impl Send for AdlxReader {}

impl Drop for AdlxReader {
    fn drop(&mut self) {
        // Release all reference-counted ADLX interfaces BEFORE calling ADLXTerminate()
        // to avoid ADLX_ORPHAN_OBJECTS.
        for dev in &mut self.devices {
            if !dev.handle.is_null() {
                // SAFETY: dev.handle is a live owned ADLX GPU interface released once here.
                unsafe {
                    ((*(*dev.handle).vtbl).release)(dev.handle);
                }
                dev.handle = ptr::null_mut();
            }
        }
        if !self.perf_services.is_null() {
            // SAFETY: perf_services is a non-null owned ADLX interface released once before ADLXTerminate.
            unsafe {
                ((*(*self.perf_services).vtbl).release)(self.perf_services);
            }
            self.perf_services = ptr::null_mut();
        }
        // SAFETY: terminate_fn was resolved from self.lib and self.lib is still a loaded module handle.
        unsafe {
            let _ = (self.terminate_fn)();
            let _ = FreeLibrary(self.lib);
        }
    }
}

impl AdlxReader {
    pub(crate) fn try_load() -> Option<Self> {
        // SAFETY: the DLL name is a valid UTF-16 literal and flags restrict loading to System32.
        let lib =
            unsafe { LoadLibraryExW(w!("amdadlx64.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
                .ok()?;

        // SAFETY: lib is a loaded module handle and ADLXQueryFullVersion matches the declared fn signature.
        let query_full_version: AdlxQueryFullVersionFn = unsafe {
            GetProcAddress(lib, PCSTR(c"ADLXQueryFullVersion".as_ptr().cast()))
                .map(|f| std::mem::transmute(f))
        }?;
        // SAFETY: lib is a loaded module handle and ADLXTerminate matches the declared fn signature.
        let terminate_fn: AdlxTerminateFn = unsafe {
            GetProcAddress(lib, PCSTR(c"ADLXTerminate".as_ptr().cast()))
                .map(|f| std::mem::transmute(f))
        }?;
        // SAFETY: lib is a loaded module handle and ADLXInitialize2 matches the declared fn signature.
        let init2_fn: Option<AdlxInitialize2Fn> = unsafe {
            GetProcAddress(lib, PCSTR(c"ADLXInitialize2".as_ptr().cast()))
                .map(|f| std::mem::transmute(f))
        };
        // SAFETY: lib is a loaded module handle and ADLXInitialize matches the declared fn signature.
        let init_fn: Option<AdlxInitializeFn> = unsafe {
            GetProcAddress(lib, PCSTR(c"ADLXInitialize".as_ptr().cast()))
                .map(|f| std::mem::transmute(f))
        };

        let mut full_version: u64 = 0;
        // SAFETY: query_full_version is a resolved ADLX export and full_version is a valid writable u64.
        let ver_res = unsafe { query_full_version(&mut full_version) };
        if ver_res != ADLX_OK {
            // SAFETY: lib was loaded by LoadLibraryExW and has not been freed on this path.
            unsafe {
                let _ = FreeLibrary(lib);
            }
            return None;
        }

        let mut system: *mut IAdlxSystem = ptr::null_mut();
        let mut adl_mapping: *mut IAdlMapping = ptr::null_mut();

        let init_ok = if let Some(init2) = init2_fn {
            // SAFETY: init2 is a resolved ADLXInitialize2 export; system and adl_mapping are valid out-pointers.
            (unsafe { init2(full_version, &mut system, &mut adl_mapping) == ADLX_OK })
                && !system.is_null()
        } else if let Some(init) = init_fn {
            // SAFETY: init is a resolved ADLXInitialize export and system is a valid out-pointer.
            (unsafe { init(full_version, &mut system) == ADLX_OK }) && !system.is_null()
        } else {
            false
        };

        if !init_ok {
            // SAFETY: ADLX init failed without returning a live system object, so lib can be freed once.
            unsafe {
                let _ = FreeLibrary(lib);
            }
            return None;
        }

        let mut perf_services: *mut IAdlxPerformanceMonitoringServices = ptr::null_mut();
        // SAFETY: system is non-null after successful init and perf_services is a valid out-pointer.
        let perf_res = unsafe {
            ((*(*system).vtbl).get_performance_monitoring_services)(system, &mut perf_services)
        };
        if perf_res != ADLX_OK || perf_services.is_null() {
            // SAFETY: ADLX was initialized and is terminated once before freeing its library module.
            unsafe {
                let _ = terminate_fn();
                let _ = FreeLibrary(lib);
            }
            return None;
        }

        let mut tuning_services: *mut IAdlxGpuTuningServices = ptr::null_mut();
        // SAFETY: system is a live ADLX system pointer and tuning_services is a valid out-pointer.
        let _ =
            unsafe { ((*(*system).vtbl).get_gpu_tuning_services)(system, &mut tuning_services) };

        let mut gpu_list: *mut IAdlxGpuList = ptr::null_mut();
        // SAFETY: system is a live ADLX system pointer and gpu_list is a valid out-pointer.
        let gpus_res = unsafe { ((*(*system).vtbl).get_gpus)(system, &mut gpu_list) };
        if gpus_res != ADLX_OK || gpu_list.is_null() {
            // SAFETY: tuning_services is released only if non-null, perf_services is owned and non-null, and ADLX/lib are live.
            unsafe {
                if !tuning_services.is_null() {
                    ((*(*tuning_services).vtbl).release)(tuning_services);
                }
                ((*(*perf_services).vtbl).release)(perf_services);
                let _ = terminate_fn();
                let _ = FreeLibrary(lib);
            }
            return None;
        }

        // SAFETY: gpu_list is non-null (checked above) and owned by this scope.
        let count = unsafe { ((*(*gpu_list).vtbl).size)(gpu_list) };
        let mut devices = Vec::with_capacity(count as usize);

        for idx in 0..count {
            let mut gpu: *mut IAdlxGpu = ptr::null_mut();
            // SAFETY: gpu_list is live, idx is within count, and gpu is a valid out-pointer.
            let at_res = unsafe { ((*(*gpu_list).vtbl).at_gpu_list)(gpu_list, idx, &mut gpu) };
            if at_res != ADLX_OK || gpu.is_null() {
                continue;
            }

            // SAFETY: gpu is non-null and name_ptr is checked non-null on ADLX_OK before reading the C string.
            let name = unsafe {
                let mut name_ptr: *const c_char = ptr::null();
                if ((*(*gpu).vtbl).name)(gpu, &mut name_ptr) == ADLX_OK && !name_ptr.is_null() {
                    CStr::from_ptr(name_ptr).to_string_lossy().into_owned()
                } else {
                    String::new()
                }
            };

            let pci_bdf = if !adl_mapping.is_null() {
                let mut bus: i32 = 0;
                let mut dev: i32 = 0;
                let mut func: i32 = 0;
                // SAFETY: adl_mapping and gpu are non-null live ADLX pointers and bus/dev/func are writable ints.
                let res = unsafe {
                    ((*(*adl_mapping).vtbl).bdf_from_adlx_gpu)(
                        adl_mapping,
                        gpu,
                        &mut bus,
                        &mut dev,
                        &mut func,
                    )
                };
                if res == ADLX_OK && bus >= 0 && dev >= 0 && func >= 0 {
                    Some((bus as u32, dev as u32, func as u32))
                } else {
                    None
                }
            } else {
                None
            };

            let (max_temp_celsius, power_limit_watts) = query_static_limits(perf_services, gpu);
            let max_core_clock_mhz = query_tuned_max_clock_mhz(tuning_services, gpu);

            devices.push(AdlxDevice {
                handle: gpu,
                name,
                pci_bdf,
                max_temp_celsius,
                max_core_clock_mhz,
                power_limit_watts,
            });
        }

        // SAFETY: gpu_list is a live owned interface and tuning_services is released only when non-null.
        unsafe {
            ((*(*gpu_list).vtbl).release)(gpu_list);
            if !tuning_services.is_null() {
                ((*(*tuning_services).vtbl).release)(tuning_services);
            }
        }

        if devices.is_empty() {
            // SAFETY: perf_services is a live owned interface and terminate_fn/lib are valid for teardown.
            unsafe {
                ((*(*perf_services).vtbl).release)(perf_services);
                let _ = terminate_fn();
                let _ = FreeLibrary(lib);
            }
            return None;
        }

        Some(Self {
            lib,
            terminate_fn,
            perf_services,
            devices,
        })
    }

    pub(crate) fn query_device(&self, device_index: usize) -> GpuSensorTelemetry {
        let Some(dev) = self.devices.get(device_index) else {
            return GpuSensorTelemetry::default();
        };

        let mut metrics: *mut IAdlxGpuMetrics = ptr::null_mut();
        // SAFETY: perf_services and dev.handle are live ADLX pointers owned by self and metrics is a valid out-pointer.
        let res = unsafe {
            ((*(*self.perf_services).vtbl).get_current_gpu_metrics)(
                self.perf_services,
                dev.handle,
                &mut metrics,
            )
        };
        if res != ADLX_OK || metrics.is_null() {
            return GpuSensorTelemetry {
                max_temp_celsius: dev.max_temp_celsius,
                max_core_clock_mhz: dev.max_core_clock_mhz,
                power_limit_watts: dev.power_limit_watts,
                ..Default::default()
            };
        }

        // SAFETY: metrics is non-null (checked above) and its vtable outlives metrics.
        let vtbl = unsafe { &*(*metrics).vtbl };

        // SAFETY: metrics and vtbl are valid and val is a writable f64 out-parameter.
        let temp_celsius = unsafe {
            let mut val: f64 = 0.0;
            let ok = ((vtbl.gpu_temperature)(metrics, &mut val) == ADLX_OK
                && val.is_finite()
                && val > 0.0
                && val < 200.0)
                || ((vtbl.gpu_hotspot_temperature)(metrics, &mut val) == ADLX_OK
                    && val.is_finite()
                    && val > 0.0
                    && val < 200.0);
            ok.then(|| val.round() as u32)
        };

        // SAFETY: metrics and vtbl are valid and val is a writable i32 out-parameter.
        let core_clock_mhz = unsafe {
            let mut val: i32 = 0;
            if (vtbl.gpu_clock_speed)(metrics, &mut val) == ADLX_OK && val >= 0 {
                Some(val as u32)
            } else {
                None
            }
        };

        // SAFETY: metrics and vtbl are valid and val is a writable i32 out-parameter.
        let memory_clock_mhz = unsafe {
            let mut val: i32 = 0;
            if (vtbl.gpu_vram_clock_speed)(metrics, &mut val) == ADLX_OK && val >= 0 {
                Some(val as u32)
            } else {
                None
            }
        };

        // SAFETY: metrics and vtbl are valid and val is a writable f64 out-parameter.
        let power_watts = unsafe {
            let mut val: f64 = 0.0;
            let ok = ((vtbl.gpu_total_board_power)(metrics, &mut val) == ADLX_OK
                && val.is_finite()
                && val >= 0.0)
                || ((vtbl.gpu_power)(metrics, &mut val) == ADLX_OK
                    && val.is_finite()
                    && val >= 0.0);
            ok.then_some(val as f32)
        };

        // SAFETY: metrics is a live reference-counted interface acquired by this call and released once here.
        unsafe {
            (vtbl.release)(metrics);
        }

        GpuSensorTelemetry {
            temp_celsius,
            power_watts,
            core_clock_mhz,
            memory_clock_mhz,
            power_limit_watts: dev.power_limit_watts,
            max_temp_celsius: dev.max_temp_celsius,
            max_core_clock_mhz: dev.max_core_clock_mhz,
        }
    }
}

fn query_static_limits(
    perf_services: *mut IAdlxPerformanceMonitoringServices,
    gpu: *mut IAdlxGpu,
) -> (Option<u32>, Option<f32>) {
    let mut support: *mut IAdlxGpuMetricsSupport = ptr::null_mut();
    // SAFETY: perf_services and gpu are non-null live ADLX pointers and support is a valid out-pointer.
    let res = unsafe {
        ((*(*perf_services).vtbl).get_supported_gpu_metrics)(perf_services, gpu, &mut support)
    };
    if res != ADLX_OK || support.is_null() {
        return (None, None);
    }

    // SAFETY: support is non-null (checked above) and its vtable outlives support.
    let vtbl = unsafe { &*(*support).vtbl };

    // SAFETY: support and vtbl are valid and min_v/max_v are writable i32 out-parameters.
    let max_temp = unsafe {
        let (mut min_v, mut max_v) = (0i32, 0i32);
        let ok = ((vtbl.get_gpu_temperature_range)(support, &mut min_v, &mut max_v) == ADLX_OK
            && max_v > 0
            && max_v < 250)
            || ((vtbl.get_gpu_hotspot_temperature_range)(support, &mut min_v, &mut max_v)
                == ADLX_OK
                && max_v > 0
                && max_v < 250);
        ok.then_some(max_v as u32)
    };

    // SAFETY: support and vtbl are valid and min_v/max_v are writable i32 out-parameters.
    let power_limit = unsafe {
        let (mut min_v, mut max_v) = (0i32, 0i32);
        let ok = ((vtbl.get_gpu_total_board_power_range)(support, &mut min_v, &mut max_v)
            == ADLX_OK
            && max_v > 0)
            || ((vtbl.get_gpu_power_range)(support, &mut min_v, &mut max_v) == ADLX_OK
                && max_v > 0);
        ok.then_some(max_v as f32)
    };

    // SAFETY: support is a live reference-counted interface acquired here and released exactly once.
    unsafe {
        (vtbl.release)(support);
    }

    (max_temp, power_limit)
}

/// Queries the actual configured maximum GPU core clock (MHz) via `IADLXManualGraphicsTuning2`.
///
/// On Navi 4+ (RDNA 4) GPUs, ADLX reports `GetGPUMaxFrequency` as a signed MHz offset from base
/// clock (where `range.min_value < 500`) rather than an absolute frequency; in that case we return
/// `None` instead of showing the misleading `GetGPUClockSpeedRange` telemetry chart ceiling.
fn query_tuned_max_clock_mhz(
    tuning_services: *mut IAdlxGpuTuningServices,
    gpu: *mut IAdlxGpu,
) -> Option<u32> {
    if tuning_services.is_null() {
        return None;
    }
    let mut supported: u8 = 0;
    // SAFETY: tuning_services is non-null (checked above), gpu is live, and supported is a writable u8.
    let sup_res = unsafe {
        ((*(*tuning_services).vtbl).is_supported_manual_gfx_tuning)(
            tuning_services,
            gpu,
            &mut supported,
        )
    };
    if sup_res != ADLX_OK || supported == 0 {
        return None;
    }

    let mut iface: *mut IAdlxInterface = ptr::null_mut();
    // SAFETY: tuning_services is non-null, gpu is live, and iface is a valid out-pointer.
    let get_res = unsafe {
        ((*(*tuning_services).vtbl).get_manual_gfx_tuning)(tuning_services, gpu, &mut iface)
    };
    if get_res != ADLX_OK || iface.is_null() {
        return None;
    }

    let mut tuning2_raw: *mut c_void = ptr::null_mut();
    // SAFETY: iface is a non-null live IADLXInterface and tuning2_raw is a valid out-pointer.
    let qi_res = unsafe {
        ((*(*iface).vtbl).query_interface)(
            iface,
            w!("IADLXManualGraphicsTuning2"),
            &mut tuning2_raw,
        )
    };
    let result = if qi_res == ADLX_OK && !tuning2_raw.is_null() {
        let tuning2 = tuning2_raw.cast::<IAdlxManualGraphicsTuning2>();
        let mut range = AdlxIntRange {
            min_value: 0,
            max_value: 0,
            step: 0,
        };
        let mut max_freq: i32 = 0;
        // SAFETY: tuning2 is a non-null interface from QueryInterface and range is a valid writable struct.
        let range_ok =
            unsafe { ((*(*tuning2).vtbl).get_gpu_max_frequency_range)(tuning2, &mut range) }
                == ADLX_OK;
        // SAFETY: tuning2 is a non-null interface from QueryInterface and max_freq is a writable i32.
        let freq_ok = unsafe { ((*(*tuning2).vtbl).get_gpu_max_frequency)(tuning2, &mut max_freq) }
            == ADLX_OK;
        // SAFETY: tuning2 was acquired via QueryInterface and is released once here.
        unsafe {
            ((*(*tuning2).vtbl).release)(tuning2);
        }
        // Only accept absolute MHz frequencies (exclude Navi 4+ signed offset ranges).
        if range_ok && freq_ok && range.min_value >= 500 && max_freq >= 500 {
            Some(max_freq as u32)
        } else {
            None
        }
    } else {
        None
    };

    // SAFETY: iface is non-null (checked above), still owned by this scope, and released exactly once.
    unsafe {
        ((*(*iface).vtbl).release)(iface);
    }

    result
}

// ---------------------------------------------------------------------------
// Adapter-to-ADLX device matching (mirrors assign_nvml_devices 3-pass logic)
// ---------------------------------------------------------------------------

fn adlx_pci_conflicts(adapter: &GpuAdapterInfo, device: &AdlxDevice) -> bool {
    let Some(pci) = adapter.pci_addr.filter(|p| p.is_trusted()) else {
        return false;
    };
    let Some((dev_bus, dev_dev, dev_func)) = device.pci_bdf else {
        return false;
    };
    (pci.bus, pci.device, pci.function) != (dev_bus, dev_dev, dev_func)
}

/// Assigns at most one ADLX device index to each AMD adapter (`vendor_id == 0x1002`):
/// 1. Exact PCI (bus, device, function) match (strict 1-to-1).
/// 2. Exact normalized name match only when both sides are uniquely named and PCI does not conflict.
/// 3. Single remaining AMD adapter + single remaining ADLX device fallback when PCI does not conflict.
pub(crate) fn assign_adlx_devices(
    adapters: &[GpuAdapterInfo],
    devices: &[AdlxDevice],
) -> Vec<Option<usize>> {
    let mut assigned = vec![None; adapters.len()];
    let mut used = vec![false; devices.len()];

    // Pass 1: trusted PCI (bus, device, function) match (strictly unique).
    for (ai, adapter) in adapters.iter().enumerate() {
        if adapter.vendor_id != AMD_VENDOR_ID {
            continue;
        }
        let Some(pci) = adapter.pci_addr.filter(|p| p.is_trusted()) else {
            continue;
        };
        let mut matches = devices
            .iter()
            .enumerate()
            .filter(|&(di, d)| !used[di] && d.pci_bdf == Some((pci.bus, pci.device, pci.function)));
        if let (Some((di, _)), None) = (matches.next(), matches.next()) {
            assigned[ai] = Some(di);
            used[di] = true;
        }
    }

    // Pass 2: strict 1-to-1 normalized exact name match without PCI conflict.
    let norm_adapters: Vec<String> = adapters
        .iter()
        .map(|a| normalize_gpu_name(&a.name))
        .collect();
    let norm_devices: Vec<String> = devices
        .iter()
        .map(|d| normalize_gpu_name(&d.name))
        .collect();

    for ai in 0..adapters.len() {
        if adapters[ai].vendor_id != AMD_VENDOR_ID || assigned[ai].is_some() {
            continue;
        }
        let target = &norm_adapters[ai];
        if target.is_empty() {
            continue;
        }
        let matching_adapters = (0..adapters.len())
            .filter(|&i| {
                adapters[i].vendor_id == AMD_VENDOR_ID
                    && assigned[i].is_none()
                    && norm_adapters[i] == *target
            })
            .count();
        if matching_adapters != 1 {
            continue;
        }
        let mut matching_devices = (0..devices.len()).filter(|&di| {
            !used[di]
                && norm_devices[di] == *target
                && !adlx_pci_conflicts(&adapters[ai], &devices[di])
        });
        if let (Some(di), None) = (matching_devices.next(), matching_devices.next()) {
            assigned[ai] = Some(di);
            used[di] = true;
        }
    }

    // Pass 3: single unbound AMD adapter + single unbound ADLX device without PCI conflict.
    let unbound_adapters: Vec<usize> = (0..adapters.len())
        .filter(|&i| adapters[i].vendor_id == AMD_VENDOR_ID && assigned[i].is_none())
        .collect();
    let unbound_devices: Vec<usize> = (0..devices.len()).filter(|&di| !used[di]).collect();
    if unbound_adapters.len() == 1
        && unbound_devices.len() == 1
        && !adlx_pci_conflicts(&adapters[unbound_adapters[0]], &devices[unbound_devices[0]])
    {
        assigned[unbound_adapters[0]] = Some(unbound_devices[0]);
    }

    assigned
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::PciAddress;

    fn mock_adlx_device(name: &str, pci_bdf: Option<(u32, u32, u32)>) -> AdlxDevice {
        AdlxDevice {
            handle: ptr::null_mut(),
            name: name.to_string(),
            pci_bdf,
            max_temp_celsius: None,
            max_core_clock_mhz: None,
            power_limit_watts: None,
        }
    }

    fn mock_amd_adapter(name: &str, pci_addr: Option<PciAddress>) -> GpuAdapterInfo {
        GpuAdapterInfo {
            name: name.to_string(),
            vendor_id: AMD_VENDOR_ID,
            pci_addr,
            ..Default::default()
        }
    }

    #[test]
    fn assign_adlx_matches_dual_amd_gpus_by_pci_bdf() {
        let adapters = vec![
            mock_amd_adapter(
                "AMD Radeon RX 9070 XT",
                Some(PciAddress {
                    bus: 3,
                    device: 0,
                    function: 0,
                }),
            ),
            mock_amd_adapter(
                "AMD Radeon(TM) Graphics",
                Some(PciAddress {
                    bus: 12,
                    device: 0,
                    function: 0,
                }),
            ),
        ];
        // Deliberately reversed order from DXGI enumeration
        let devices = vec![
            mock_adlx_device("AMD Radeon(TM) Graphics", Some((12, 0, 0))),
            mock_adlx_device("AMD Radeon RX 9070 XT", Some((3, 0, 0))),
        ];
        assert_eq!(
            assign_adlx_devices(&adapters, &devices),
            vec![Some(1), Some(0)]
        );
    }

    #[test]
    fn assign_adlx_falls_back_to_name_when_pci_missing() {
        let adapters = vec![
            mock_amd_adapter("AMD Radeon RX 9070 XT", None),
            mock_amd_adapter("AMD Radeon(TM) Graphics", None),
        ];
        let devices = vec![
            mock_adlx_device("AMD Radeon(TM) Graphics", None),
            mock_adlx_device("AMD Radeon RX 9070 XT", None),
        ];
        assert_eq!(
            assign_adlx_devices(&adapters, &devices),
            vec![Some(1), Some(0)]
        );
    }

    #[test]
    fn assign_adlx_rejects_pci_conflict() {
        let adapters = vec![mock_amd_adapter(
            "AMD Radeon RX 9070 XT",
            Some(PciAddress {
                bus: 3,
                device: 0,
                function: 0,
            }),
        )];
        let devices = vec![mock_adlx_device("AMD Radeon RX 9070 XT", Some((9, 0, 0)))];
        assert_eq!(assign_adlx_devices(&adapters, &devices), vec![None]);
    }

    #[test]
    fn assign_adlx_ignores_non_amd_adapters() {
        let adapters = vec![
            GpuAdapterInfo {
                name: "NVIDIA GeForce RTX 4090".to_string(),
                vendor_id: 0x10DE,
                pci_addr: Some(PciAddress {
                    bus: 1,
                    device: 0,
                    function: 0,
                }),
                ..Default::default()
            },
            mock_amd_adapter(
                "AMD Radeon(TM) Graphics",
                Some(PciAddress {
                    bus: 12,
                    device: 0,
                    function: 0,
                }),
            ),
        ];
        let devices = vec![mock_adlx_device(
            "AMD Radeon(TM) Graphics",
            Some((12, 0, 0)),
        )];
        assert_eq!(
            assign_adlx_devices(&adapters, &devices),
            vec![None, Some(0)]
        );
    }

    #[test]
    #[ignore = "live hardware probe; run with --ignored --nocapture"]
    fn live_adlx_probe_prints_local_amd_telemetry() {
        let mut collector = crate::gpu::GpuCollector::new();
        let _ = collector.sample();
        std::thread::sleep(std::time::Duration::from_millis(250));
        let sample = collector.sample();
        for (i, gpu) in sample.adapters.iter().enumerate() {
            println!(
                "GPU {i}: {} (vendor=0x{:04X}) | temp={:?}C (max={:?}C) | core={:?}MHz (max={:?}MHz) | vram_clk={:?}MHz | power={:?}W (limit={:?}W)",
                gpu.name,
                gpu.vendor_id,
                gpu.temp_celsius,
                gpu.max_temp_celsius,
                gpu.core_clock_mhz,
                gpu.max_core_clock_mhz,
                gpu.memory_clock_mhz,
                gpu.power_watts,
                gpu.power_limit_watts,
            );
        }
        assert!(!sample.adapters.is_empty());
    }
}
