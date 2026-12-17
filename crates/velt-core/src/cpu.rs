//! CPU usage and estimated frequency across all processor groups.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::core::{PCWSTR, s, w};

use crate::decode_utf16_nul;

/// Identifies which counter backend produced the current CPU utilization reading.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CpuSource {
    #[default]
    Pending,
    PdhUtility,
    PdhTime,
    NtFallback,
}

/// Result of a single CPU telemetry sample.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CpuSample {
    pub percent: Option<f32>,
    /// Time-basis total CPU utilization (`% Processor Time` or NT fallback), matching
    /// per-process and kernel CPU basis even when `percent` uses `% Processor Utility`.
    pub time_percent: Option<f32>,
    pub live_mhz: u32,
    /// True when `live_mhz` came from a valid live `% Processor Performance` reading;
    /// false when it fell back to the static registry base clock (`base_mhz`).
    pub cpu_mhz_is_live: bool,
    pub source: CpuSource,
}

const PDH_FALLBACK_THRESHOLD: u8 = 3;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CpuPdhState {
    last_valid_pct: Option<f32>,
    last_valid_time_pct: Option<f32>,
    last_valid_source: CpuSource,
    consecutive_pdh_failures: u8,
}

impl CpuPdhState {
    pub fn reset_for_mode_change(&mut self) {
        self.last_valid_pct = None;
        self.last_valid_time_pct = None;
        self.last_valid_source = CpuSource::Pending;
        self.consecutive_pdh_failures = 0;
    }

    pub fn resolve(
        &mut self,
        pdh_reading: Option<(f32, CpuSource)>,
        time_pdh: Option<f32>,
        fallback_pct: Option<f32>,
        live_mhz: u32,
        cpu_mhz_is_live: bool,
    ) -> CpuSample {
        let nt_clamped = fallback_pct
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(0.0, 100.0));

        if let Some((pct, source)) = pdh_reading {
            let time_percent = match source {
                CpuSource::PdhTime => Some(pct),
                _ => time_pdh.or(nt_clamped),
            };
            self.consecutive_pdh_failures = 0;
            self.last_valid_pct = Some(pct);
            self.last_valid_time_pct = time_percent;
            self.last_valid_source = source;
            return CpuSample {
                percent: Some(pct),
                time_percent,
                live_mhz,
                cpu_mhz_is_live,
                source,
            };
        }

        self.consecutive_pdh_failures = self.consecutive_pdh_failures.saturating_add(1);
        if self.consecutive_pdh_failures < PDH_FALLBACK_THRESHOLD
            && let Some(held) = self.last_valid_pct
            && matches!(
                self.last_valid_source,
                CpuSource::PdhUtility | CpuSource::PdhTime
            )
        {
            let time_percent = match self.last_valid_source {
                CpuSource::PdhTime => Some(held),
                _ => time_pdh.or(self.last_valid_time_pct).or(nt_clamped),
            };
            return CpuSample {
                percent: Some(held),
                time_percent,
                live_mhz,
                cpu_mhz_is_live,
                source: self.last_valid_source,
            };
        }

        if let Some(nt) = nt_clamped {
            CpuSample {
                percent: Some(nt),
                time_percent: Some(nt),
                live_mhz,
                cpu_mhz_is_live,
                source: CpuSource::NtFallback,
            }
        } else {
            CpuSample {
                percent: None,
                time_percent: None,
                live_mhz,
                cpu_mhz_is_live,
                source: CpuSource::Pending,
            }
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct PdhFmtCounterValue {
    status: u32,
    double_value: f64,
}

type PdhOpenQueryWFn = unsafe extern "system" fn(
    data_source: PCWSTR,
    user_data: usize,
    query: *mut *mut c_void,
) -> u32;
type PdhAddEnglishCounterWFn = unsafe extern "system" fn(
    query: *mut c_void,
    full_counter_path: PCWSTR,
    user_data: usize,
    counter: *mut *mut c_void,
) -> u32;
type PdhCollectQueryDataFn = unsafe extern "system" fn(query: *mut c_void) -> u32;
type PdhGetFormattedCounterValueFn = unsafe extern "system" fn(
    counter: *mut c_void,
    format: u32,
    counter_type: *mut u32,
    value: *mut PdhFmtCounterValue,
) -> u32;
type PdhCloseQueryFn = unsafe extern "system" fn(query: *mut c_void) -> u32;

const PDH_REINIT_BACKOFF: Duration = Duration::from_secs(10);

/// Queries CPU utilization (`% Processor Time` by default, or `% Processor Utility` when
/// `use_utility` is enabled) and live frequency (`% Processor Performance * base MHz`), with
/// hysteresis-guarded all-processor-group NT counter fallback.
pub(crate) struct CpuCollector {
    pdh_lib: HMODULE,
    query: *mut c_void,
    time_counter: *mut c_void,
    utility_counter: *mut c_void,
    perf_counter: *mut c_void,
    use_utility: bool,
    collect_fn: Option<PdhCollectQueryDataFn>,
    get_val_fn: Option<PdhGetFormattedCounterValueFn>,
    close_fn: Option<PdhCloseQueryFn>,
    primed: bool,
    pdh_state: CpuPdhState,
    last_init_attempt: Option<Instant>,
}

// SAFETY: PDH query handles are only accessed by the single SystemCollector owner thread.
unsafe impl Send for CpuCollector {}

impl CpuCollector {
    pub fn new() -> Self {
        let mut collector = Self {
            pdh_lib: HMODULE::default(),
            query: std::ptr::null_mut(),
            time_counter: std::ptr::null_mut(),
            utility_counter: std::ptr::null_mut(),
            perf_counter: std::ptr::null_mut(),
            use_utility: false,
            collect_fn: None,
            get_val_fn: None,
            close_fn: None,
            primed: false,
            pdh_state: CpuPdhState::default(),
            last_init_attempt: None,
        };
        collector.init_pdh();
        collector
    }

    pub fn set_use_utility(&mut self, use_utility: bool) {
        if self.use_utility != use_utility {
            self.use_utility = use_utility;
            self.pdh_state.reset_for_mode_change();
        }
    }

    fn init_pdh(&mut self) {
        self.last_init_attempt = Some(Instant::now());
        if !self.query.is_null()
            && let Some(close) = self.close_fn
        {
            // SAFETY: self.query was opened by PdhOpenQueryW and is closed before rebuilding.
            unsafe {
                let _ = close(self.query);
            }
        }
        self.query = std::ptr::null_mut();
        self.time_counter = std::ptr::null_mut();
        self.utility_counter = std::ptr::null_mut();
        self.perf_counter = std::ptr::null_mut();
        self.collect_fn = None;
        self.get_val_fn = None;
        self.close_fn = None;
        self.primed = false;

        if self.pdh_lib.is_invalid() || self.pdh_lib.0.is_null() {
            // SAFETY: dynamically loading pdh.dll for CPU time/utility and frequency telemetry.
            let Ok(lib) = (unsafe { LoadLibraryW(w!("pdh.dll")) }) else {
                return;
            };
            self.pdh_lib = lib;
        }
        let lib = self.pdh_lib;
        // SAFETY: resolving standard PDH functions from pdh.dll.
        unsafe {
            let (Some(open), Some(add), Some(collect), Some(get_val), Some(close)) = (
                GetProcAddress(lib, s!("PdhOpenQueryW")),
                GetProcAddress(lib, s!("PdhAddEnglishCounterW")),
                GetProcAddress(lib, s!("PdhCollectQueryData")),
                GetProcAddress(lib, s!("PdhGetFormattedCounterValue")),
                GetProcAddress(lib, s!("PdhCloseQuery")),
            ) else {
                return;
            };
            let open_fn: PdhOpenQueryWFn = std::mem::transmute(open);
            let add_fn: PdhAddEnglishCounterWFn = std::mem::transmute(add);
            let collect_fn: PdhCollectQueryDataFn = std::mem::transmute(collect);
            let get_val_fn: PdhGetFormattedCounterValueFn = std::mem::transmute(get_val);
            let close_fn: PdhCloseQueryFn = std::mem::transmute(close);

            let mut query: *mut c_void = std::ptr::null_mut();
            if open_fn(PCWSTR::null(), 0, &mut query) != 0 || query.is_null() {
                return;
            }
            let mut time_counter: *mut c_void = std::ptr::null_mut();
            if add_fn(
                query,
                w!("\\Processor Information(_Total)\\% Processor Time"),
                0,
                &mut time_counter,
            ) != 0
                || time_counter.is_null()
            {
                time_counter = std::ptr::null_mut();
            }
            let mut utility_counter: *mut c_void = std::ptr::null_mut();
            if add_fn(
                query,
                w!("\\Processor Information(_Total)\\% Processor Utility"),
                0,
                &mut utility_counter,
            ) != 0
                || utility_counter.is_null()
            {
                utility_counter = std::ptr::null_mut();
            }
            if time_counter.is_null() && utility_counter.is_null() {
                let _ = close_fn(query);
                return;
            }
            let mut perf_counter: *mut c_void = std::ptr::null_mut();
            if add_fn(
                query,
                w!("\\Processor Information(_Total)\\% Processor Performance"),
                0,
                &mut perf_counter,
            ) != 0
                || perf_counter.is_null()
            {
                perf_counter = std::ptr::null_mut();
            }
            self.query = query;
            self.time_counter = time_counter;
            self.utility_counter = utility_counter;
            self.perf_counter = perf_counter;
            self.collect_fn = Some(collect_fn);
            self.get_val_fn = Some(get_val_fn);
            self.close_fn = Some(close_fn);
            self.primed = false;
        }
    }

    pub fn sample(&mut self, base_mhz: u32, fallback_pct: Option<f32>) -> CpuSample {
        let active_counter_missing = if self.use_utility {
            self.utility_counter.is_null()
        } else {
            self.time_counter.is_null()
        };
        let missing_required = self.collect_fn.is_none()
            || self.get_val_fn.is_none()
            || self.query.is_null()
            || active_counter_missing
            || self.perf_counter.is_null();
        if missing_required
            && self
                .last_init_attempt
                .is_none_or(|t| t.elapsed() >= PDH_REINIT_BACKOFF)
        {
            self.init_pdh();
        }
        let (Some(collect), Some(get_val)) = (self.collect_fn, self.get_val_fn) else {
            return match fallback_pct.filter(|v| v.is_finite()) {
                Some(pct) => {
                    let clamped = pct.clamp(0.0, 100.0);
                    CpuSample {
                        percent: Some(clamped),
                        time_percent: Some(clamped),
                        live_mhz: base_mhz,
                        cpu_mhz_is_live: false,
                        source: CpuSource::NtFallback,
                    }
                }
                None => CpuSample {
                    percent: None,
                    time_percent: None,
                    live_mhz: base_mhz,
                    cpu_mhz_is_live: false,
                    source: CpuSource::Pending,
                },
            };
        };
        if self.query.is_null() || (self.time_counter.is_null() && self.utility_counter.is_null()) {
            return match fallback_pct.filter(|v| v.is_finite()) {
                Some(pct) => {
                    let clamped = pct.clamp(0.0, 100.0);
                    CpuSample {
                        percent: Some(clamped),
                        time_percent: Some(clamped),
                        live_mhz: base_mhz,
                        cpu_mhz_is_live: false,
                        source: CpuSource::NtFallback,
                    }
                }
                None => CpuSample {
                    percent: None,
                    time_percent: None,
                    live_mhz: base_mhz,
                    cpu_mhz_is_live: false,
                    source: CpuSource::Pending,
                },
            };
        }
        // SAFETY: query and counters are open PDH handles owned by CpuCollector.
        if unsafe { collect(self.query) } != 0 {
            self.primed = false;
            return self
                .pdh_state
                .resolve(None, None, fallback_pct, base_mhz, false);
        }
        if !self.primed {
            self.primed = true;
            return self
                .pdh_state
                .resolve(None, None, fallback_pct, base_mhz, false);
        }

        const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
        const PDH_FMT_NOCAP100: u32 = 0x0000_8000;
        let read_counter = |counter: *mut c_void, is_utility: bool| -> Option<f32> {
            if counter.is_null() {
                return None;
            }
            let mut val = PdhFmtCounterValue::default();
            let format = if is_utility {
                PDH_FMT_DOUBLE | PDH_FMT_NOCAP100
            } else {
                PDH_FMT_DOUBLE
            };
            // SAFETY: val is writable PdhFmtCounterValue and counter is an open PDH handle.
            let ok = unsafe { get_val(counter, format, std::ptr::null_mut(), &mut val) } == 0
                && is_valid_pdh_status(val.status);
            if !ok {
                return None;
            }
            if is_utility {
                validate_cpu_utility(val.double_value)
            } else {
                validate_cpu_time(val.double_value)
            }
        };

        let time_pct = read_counter(self.time_counter, false);
        let utility_pct = read_counter(self.utility_counter, true);
        let preferred_pdh = if self.use_utility {
            utility_pct.map(|v| (v, CpuSource::PdhUtility))
        } else {
            time_pct.map(|v| (v, CpuSource::PdhTime))
        };

        let (live_mhz, cpu_mhz_is_live) = if !self.perf_counter.is_null() {
            let mut perf_val = PdhFmtCounterValue::default();
            // SAFETY: perf_val is writable PdhFmtCounterValue.
            let perf_ok = unsafe {
                get_val(
                    self.perf_counter,
                    PDH_FMT_DOUBLE | PDH_FMT_NOCAP100,
                    std::ptr::null_mut(),
                    &mut perf_val,
                )
            } == 0
                && is_valid_pdh_status(perf_val.status);
            if perf_ok {
                compute_live_mhz_checked(base_mhz, perf_val.double_value)
            } else {
                (base_mhz, false)
            }
        } else {
            (base_mhz, false)
        };

        self.pdh_state.resolve(
            preferred_pdh,
            time_pct,
            fallback_pct,
            live_mhz,
            cpu_mhz_is_live,
        )
    }
}

impl Drop for CpuCollector {
    fn drop(&mut self) {
        if !self.query.is_null()
            && let Some(close) = self.close_fn
        {
            // SAFETY: query is an open PDH handle owned by CpuCollector.
            let _ = unsafe { close(self.query) };
        }
        if !self.pdh_lib.is_invalid() {
            // SAFETY: pdh_lib was loaded via LoadLibraryW and owned by CpuCollector.
            let _ = unsafe { FreeLibrary(self.pdh_lib) };
        }
    }
}

pub(crate) const fn is_valid_pdh_status(status: u32) -> bool {
    status == 0 || status == 1
}

/// Validates `% Processor Utility` (allowing turbo boost > 100%, clamping to `0.0..=100.0`).
/// Rejects non-finite and clearly invalid negative values (`< -0.5`).
pub(crate) fn validate_cpu_utility(utility_percent: f64) -> Option<f32> {
    if utility_percent.is_finite() && utility_percent >= -0.5 {
        Some(utility_percent.clamp(0.0, 100.0) as f32)
    } else {
        None
    }
}

/// Validates `% Processor Time`, rejecting non-finite, `< -0.5`, and bogus `> 105.0` values.
pub(crate) fn validate_cpu_time(time_percent: f64) -> Option<f32> {
    if time_percent.is_finite() && (-0.5..=105.0).contains(&time_percent) {
        Some(time_percent.clamp(0.0, 100.0) as f32)
    } else {
        None
    }
}

#[cfg(test)]
pub(crate) fn select_cpu_percent(
    use_utility: bool,
    time_pct: Option<f32>,
    utility_pct: Option<f32>,
    fallback_pct: Option<f32>,
) -> Option<f32> {
    (if use_utility { utility_pct } else { time_pct }).or(fallback_pct)
}

#[cfg(test)]
pub(crate) fn clamp_cpu_utility(utility_percent: f64) -> Option<f32> {
    validate_cpu_utility(utility_percent)
}

/// Computes live MHz from `base_mhz * (% Processor Performance / 100)` without capping
/// `% Processor Performance` at 100%. Returns `(base_mhz, false)` if the result is unavailable,
/// non-finite, non-positive, or out of `u32` range.
pub(crate) fn compute_live_mhz_checked(base_mhz: u32, perf_percent: f64) -> (u32, bool) {
    if base_mhz == 0 || !perf_percent.is_finite() || perf_percent <= 0.0 {
        return (base_mhz, false);
    }
    let scaled = (base_mhz as f64) * (perf_percent / 100.0);
    if !scaled.is_finite() || scaled <= 0.0 {
        return (base_mhz, false);
    }
    let rounded = scaled.round();
    if !(1.0..=u32::MAX as f64).contains(&rounded) {
        return (base_mhz, false);
    }
    (rounded as u32, true)
}

#[cfg(test)]
pub(crate) fn compute_live_mhz(base_mhz: u32, perf_percent: f64) -> u32 {
    compute_live_mhz_checked(base_mhz, perf_percent).0
}

pub(crate) fn cpu_percent_from_system_times(prev: (u64, u64, u64), curr: (u64, u64, u64)) -> f32 {
    let idle_delta = curr.0.saturating_sub(prev.0);
    let kernel_delta = curr.1.saturating_sub(prev.1);
    let user_delta = curr.2.saturating_sub(prev.2);
    let total = kernel_delta.saturating_add(user_delta);
    if total == 0 {
        return 0.0;
    }
    let busy = total.saturating_sub(idle_delta);
    ((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
}

pub(super) fn read_info() -> (String, u32) {
    read_from_registry(w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"))
}

fn read_from_registry(subkey: PCWSTR) -> (String, u32) {
    let name = read_name(subkey).unwrap_or_else(|| "CPU".to_owned());
    let mut mhz = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: subkey is static UTF-16; mhz provides size bytes of writable storage.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey,
            w!("~MHz"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut mhz as *mut u32).cast()),
            Some(&mut size),
        )
    };
    (name, if status.is_ok() { mhz } else { 0 })
}

fn read_name(subkey: PCWSTR) -> Option<String> {
    let mut size = 0;
    // SAFETY: subkey is static UTF-16; only the required byte count is requested.
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey,
            w!("ProcessorNameString"),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    let mut buffer = vec![0u16; (size as usize).div_ceil(size_of::<u16>())];
    // SAFETY: buffer has at least size writable bytes; value type is restricted to REG_SZ.
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey,
            w!("ProcessorNameString"),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    let name = decode_utf16_nul(&buffer).trim().to_owned();
    if name.is_empty() { None } else { Some(name) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utility_setting_survives_deferred_initialization() -> Result<(), crate::CoreError> {
        let mut collector = crate::SystemCollector::new_fast()?;
        collector.set_cpu_use_utility(true);
        assert!(collector.cpu.is_none());
        collector.init_telemetry();
        assert!(collector.cpu.as_ref().is_some_and(|c| c.use_utility));
        collector.set_cpu_use_utility(false);
        assert!(collector.cpu.as_ref().is_some_and(|c| !c.use_utility));
        Ok(())
    }

    #[test]
    fn live_frequency_reads_uncapped_performance() {
        unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
            0
        }
        unsafe extern "system" fn read(
            _: *mut c_void,
            flags: u32,
            _: *mut u32,
            value: *mut PdhFmtCounterValue,
        ) -> u32 {
            // SAFETY: sample passes a writable PdhFmtCounterValue for this synchronous call.
            unsafe {
                (*value).status = 0;
                (*value).double_value = if flags & 0x8000 != 0 { 150.0 } else { 100.0 };
            }
            0
        }
        let handle = std::ptr::dangling_mut::<c_void>();
        let mut cpu = CpuCollector {
            pdh_lib: HMODULE::default(),
            query: handle,
            time_counter: handle,
            utility_counter: handle,
            perf_counter: handle,
            use_utility: false,
            collect_fn: Some(collect),
            get_val_fn: Some(read),
            close_fn: None,
            primed: true,
            pdh_state: CpuPdhState::default(),
            last_init_attempt: Some(Instant::now()),
        };
        assert_eq!(
            cpu.sample(3000, Some(12.0)),
            CpuSample {
                percent: Some(100.0),
                time_percent: Some(100.0),
                live_mhz: 4500,
                cpu_mhz_is_live: true,
                source: CpuSource::PdhTime,
            }
        );
        // Transient re-prime holds last valid PDH value instead of dropping to None/NT.
        cpu.primed = false;
        assert_eq!(
            cpu.sample(3000, None),
            CpuSample {
                percent: Some(100.0),
                time_percent: Some(100.0),
                live_mhz: 3000,
                cpu_mhz_is_live: false,
                source: CpuSource::PdhTime,
            }
        );
        assert_eq!(
            cpu.sample(3000, None),
            CpuSample {
                percent: Some(100.0),
                time_percent: Some(100.0),
                live_mhz: 4500,
                cpu_mhz_is_live: true,
                source: CpuSource::PdhTime,
            }
        );
        unsafe extern "system" fn unavailable(_: *mut c_void) -> u32 {
            1
        }
        cpu.collect_fn = Some(unavailable);
        // 1st and 2nd consecutive PDH failures hold the last valid PDH reading (hysteresis).
        assert_eq!(
            cpu.sample(3000, Some(0.0)),
            CpuSample {
                percent: Some(100.0),
                time_percent: Some(100.0),
                live_mhz: 3000,
                cpu_mhz_is_live: false,
                source: CpuSource::PdhTime,
            }
        );
        assert!(!cpu.primed);
        assert_eq!(
            cpu.sample(3000, Some(15.0)),
            CpuSample {
                percent: Some(100.0),
                time_percent: Some(100.0),
                live_mhz: 3000,
                cpu_mhz_is_live: false,
                source: CpuSource::PdhTime,
            }
        );
        // 3rd consecutive PDH failure falls back to NT Time.
        assert_eq!(
            cpu.sample(3000, Some(15.0)),
            CpuSample {
                percent: Some(15.0),
                time_percent: Some(15.0),
                live_mhz: 3000,
                cpu_mhz_is_live: false,
                source: CpuSource::NtFallback,
            }
        );
        // Recovery: re-prime tick still stays on NT fallback until PDH returns a valid reading.
        cpu.collect_fn = Some(collect);
        assert_eq!(
            cpu.sample(3000, Some(18.0)),
            CpuSample {
                percent: Some(18.0),
                time_percent: Some(18.0),
                live_mhz: 3000,
                cpu_mhz_is_live: false,
                source: CpuSource::NtFallback,
            }
        );
        assert!(cpu.primed);
        assert_eq!(
            cpu.sample(3000, Some(18.0)),
            CpuSample {
                percent: Some(100.0),
                time_percent: Some(100.0),
                live_mhz: 4500,
                cpu_mhz_is_live: true,
                source: CpuSource::PdhTime,
            }
        );
    }

    #[test]
    fn utility_counter_uses_nocap100_and_preserves_time_basis() {
        unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
            0
        }
        unsafe extern "system" fn read(
            counter: *mut c_void,
            flags: u32,
            _: *mut u32,
            value: *mut PdhFmtCounterValue,
        ) -> u32 {
            // SAFETY: sample passes a valid tag pointer and writable PdhFmtCounterValue for this synchronous call.
            unsafe {
                (*value).status = 0;
                match *(counter.cast::<u8>()) {
                    1 => {
                        // time_counter must NOT pass PDH_FMT_NOCAP100
                        assert_eq!(flags & 0x8000, 0);
                        (*value).double_value = 42.0;
                    }
                    2 => {
                        // utility_counter MUST pass PDH_FMT_NOCAP100 and clamps turbo > 100%
                        assert_ne!(flags & 0x8000, 0);
                        (*value).double_value = 135.0;
                    }
                    3 => {
                        assert_ne!(flags & 0x8000, 0);
                        (*value).double_value = 120.0;
                    }
                    _ => unreachable!(),
                }
            }
            0
        }
        let mut tags = [1u8, 2, 3];
        let mut cpu = CpuCollector {
            pdh_lib: HMODULE::default(),
            query: std::ptr::dangling_mut::<c_void>(),
            time_counter: (&raw mut tags[0]).cast::<c_void>(),
            utility_counter: (&raw mut tags[1]).cast::<c_void>(),
            perf_counter: (&raw mut tags[2]).cast::<c_void>(),
            use_utility: true,
            collect_fn: Some(collect),
            get_val_fn: Some(read),
            close_fn: None,
            primed: true,
            pdh_state: CpuPdhState::default(),
            last_init_attempt: Some(Instant::now()),
        };
        assert_eq!(
            cpu.sample(3000, Some(40.0)),
            CpuSample {
                percent: Some(100.0),
                time_percent: Some(42.0),
                live_mhz: 3600,
                cpu_mhz_is_live: true,
                source: CpuSource::PdhUtility,
            }
        );
    }

    #[test]
    fn pdh_state_hysteresis_and_validation() {
        let mut state = CpuPdhState::default();
        // Cold start without PDH or NT -> Pending.
        assert_eq!(
            state.resolve(None, None, None, 2400, false),
            CpuSample {
                percent: None,
                time_percent: None,
                live_mhz: 2400,
                cpu_mhz_is_live: false,
                source: CpuSource::Pending,
            }
        );
        // Valid PDH Utility reading preserves Time-basis percent alongside Utility percent.
        assert_eq!(
            state.resolve(
                Some((42.5, CpuSource::PdhUtility)),
                Some(28.0),
                Some(30.0),
                3200,
                true,
            ),
            CpuSample {
                percent: Some(42.5),
                time_percent: Some(28.0),
                live_mhz: 3200,
                cpu_mhz_is_live: true,
                source: CpuSource::PdhUtility,
            }
        );
        // 1st transient failure prefers fresh live time_pdh over stale held time_percent.
        assert_eq!(
            state.resolve(None, Some(29.5), Some(30.0), 3200, false),
            CpuSample {
                percent: Some(42.5),
                time_percent: Some(29.5),
                live_mhz: 3200,
                cpu_mhz_is_live: false,
                source: CpuSource::PdhUtility,
            }
        );
        // 2nd transient failure without live time_pdh holds previous time_percent (28.0).
        assert_eq!(
            state.resolve(None, None, Some(31.0), 3200, false),
            CpuSample {
                percent: Some(42.5),
                time_percent: Some(28.0),
                live_mhz: 3200,
                cpu_mhz_is_live: false,
                source: CpuSource::PdhUtility,
            }
        );
        // 3rd consecutive failure transitions to NT fallback.
        assert_eq!(
            state.resolve(None, None, Some(32.0), 3200, false),
            CpuSample {
                percent: Some(32.0),
                time_percent: Some(32.0),
                live_mhz: 3200,
                cpu_mhz_is_live: false,
                source: CpuSource::NtFallback,
            }
        );
        // Clean PDH reading restores PdhUtility and resets failure counter.
        assert_eq!(
            state.resolve(
                Some((55.0, CpuSource::PdhUtility)),
                Some(35.0),
                Some(33.0),
                3500,
                true,
            ),
            CpuSample {
                percent: Some(55.0),
                time_percent: Some(35.0),
                live_mhz: 3500,
                cpu_mhz_is_live: true,
                source: CpuSource::PdhUtility,
            }
        );
        assert_eq!(
            state.resolve(None, None, Some(34.0), 3500, false),
            CpuSample {
                percent: Some(55.0),
                time_percent: Some(35.0),
                live_mhz: 3500,
                cpu_mhz_is_live: false,
                source: CpuSource::PdhUtility,
            }
        );

        // Live frequency checked helper (Issue #31):
        assert_eq!(compute_live_mhz_checked(3200, 170.0), (5440, true));
        assert_eq!(compute_live_mhz_checked(3200, f64::NAN), (3200, false));
        assert_eq!(compute_live_mhz_checked(3200, f64::INFINITY), (3200, false));
        assert_eq!(compute_live_mhz_checked(3200, -10.0), (3200, false));
        assert_eq!(compute_live_mhz_checked(3200, 0.0), (3200, false));
        assert_eq!(compute_live_mhz_checked(0, 150.0), (0, false));
        assert_eq!(compute_live_mhz_checked(3200, 1e12), (3200, false));

        // Validation boundaries:
        assert_eq!(validate_cpu_utility(-0.4), Some(0.0));
        assert_eq!(validate_cpu_utility(-0.6), None);
        assert_eq!(validate_cpu_utility(135.0), Some(100.0));
        assert_eq!(validate_cpu_utility(f64::NAN), None);
        assert_eq!(validate_cpu_time(-0.4), Some(0.0));
        assert_eq!(validate_cpu_time(-0.6), None);
        assert_eq!(validate_cpu_time(104.5), Some(100.0));
        assert_eq!(validate_cpu_time(105.1), None);
        assert_eq!(validate_cpu_time(f64::INFINITY), None);
    }

    #[test]
    fn missing_perf_counter_triggers_reinit_after_backoff() {
        let handle = std::ptr::dangling_mut::<c_void>();
        let mut cpu = CpuCollector {
            pdh_lib: HMODULE::default(),
            query: handle,
            time_counter: handle,
            utility_counter: handle,
            perf_counter: std::ptr::null_mut(),
            use_utility: false,
            collect_fn: None,
            get_val_fn: None,
            close_fn: None,
            primed: true,
            pdh_state: CpuPdhState::default(),
            last_init_attempt: Some(Instant::now() - PDH_REINIT_BACKOFF - Duration::from_secs(1)),
        };
        let before = cpu.last_init_attempt;
        let sample = cpu.sample(3000, Some(20.0));
        assert_ne!(cpu.last_init_attempt, before);
        assert_eq!(sample.percent, Some(20.0).or(sample.percent));
        // If PDH is unavailable in test env, frequency must remain marked non-live.
        if cpu.perf_counter.is_null() {
            assert!(!sample.cpu_mhz_is_live);
        }
    }

    #[test]
    fn missing_registry_key_uses_cpu_defaults() {
        assert_eq!(
            read_from_registry(w!(
                "HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\VeltMissingCpu"
            )),
            ("CPU".to_owned(), 0)
        );
    }
}
