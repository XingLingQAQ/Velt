//! CPU usage and estimated frequency across all processor groups.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Power::{
    CallNtPowerInformation, POWER_INFORMATION_LEVEL, ProcessorInformation,
};
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::Threading::{GetActiveProcessorCount, GetActiveProcessorGroupCount};
use windows::core::{PCWSTR, s, w};

use crate::decode_utf16_nul;

const SYSTEM_PROCESSOR_PERFORMANCE_DISTRIBUTION: u32 = 100;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xc0000004_u32 as i32;
const PROCESSOR_INFORMATION_EX: POWER_INFORMATION_LEVEL = POWER_INFORMATION_LEVEL(46);

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformationEx(
        information_class: u32,
        input: *const c_void,
        input_length: u32,
        information: *mut c_void,
        information_length: u32,
        return_length: *mut u32,
    ) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessorPowerInfo {
    number: u32,
    max_mhz: u32,
    current_mhz: u32,
    mhz_limit: u32,
    max_idle_state: u32,
    current_idle_state: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SystemProcessorPerformanceHitcount {
    hits: u64,
    percent_frequency: u8,
}

type PpmProcessorStates = (u32, Vec<(u64, u8)>);

#[derive(Debug, Clone, PartialEq, Eq)]
struct PpmGroupSnapshot {
    group: u16,
    /// `(processor_number, Vec<(hits, percent_frequency)>)`
    processors: Vec<PpmProcessorStates>,
}

/// Tracks Windows PPM per-processor performance state distributions across all processor groups
/// and pairs each logical processor with its own `ProcessorPowerInfo::max_mhz` reference.
struct PpmFrequencyTracker {
    enabled: bool,
    prev: Vec<PpmGroupSnapshot>,
    scratch: Vec<u8>,
}

impl PpmFrequencyTracker {
    fn new() -> Self {
        Self {
            enabled: true,
            prev: Vec::new(),
            scratch: Vec::with_capacity(4096),
        }
    }

    #[cfg(test)]
    fn disabled() -> Self {
        Self {
            enabled: false,
            prev: Vec::new(),
            scratch: Vec::new(),
        }
    }

    /// Queries per-logical-processor power info for `group`.
    /// Single-group systems use `ProcessorInformation`; multi-group systems use
    /// `ProcessorInformationEx` (46) with the `u16` group number input so each group's
    /// logical processors are queried explicitly without assuming legacy concatenation.
    fn query_group_power_info(group: u16, group_count: u16) -> Option<Vec<ProcessorPowerInfo>> {
        // SAFETY: Win32 processor count query requires no pointers.
        let count = unsafe { GetActiveProcessorCount(group) } as usize;
        if count == 0 {
            return None;
        }
        let mut info = vec![ProcessorPowerInfo::default(); count];
        let byte_len = u32::try_from(count.saturating_mul(size_of::<ProcessorPowerInfo>())).ok()?;
        if byte_len == 0 {
            return None;
        }
        let status = if group_count == 1 {
            // SAFETY: info provides byte_len writable bytes for ProcessorInformation.
            unsafe {
                CallNtPowerInformation(
                    ProcessorInformation,
                    None,
                    0,
                    Some(info.as_mut_ptr().cast()),
                    byte_len,
                )
            }
        } else {
            // SAFETY: group is a valid u16 input (2 bytes) and info provides byte_len writable bytes
            // for ProcessorInformationEx (46).
            unsafe {
                CallNtPowerInformation(
                    PROCESSOR_INFORMATION_EX,
                    Some((&raw const group).cast()),
                    size_of::<u16>() as u32,
                    Some(info.as_mut_ptr().cast()),
                    byte_len,
                )
            }
        };
        if status.0 < 0 {
            return None;
        }
        Some(info)
    }

    fn query_group_distribution(&mut self, group: u16) -> Option<PpmGroupSnapshot> {
        if self.scratch.len() < 4096 {
            self.scratch.resize(4096, 0);
        }
        for _ in 0..4 {
            let len = u32::try_from(self.scratch.len()).ok()?;
            let mut returned = 0u32;
            // SAFETY: group is a valid u16 input and scratch has len writable bytes.
            let status = unsafe {
                NtQuerySystemInformationEx(
                    SYSTEM_PROCESSOR_PERFORMANCE_DISTRIBUTION,
                    (&raw const group).cast(),
                    size_of::<u16>() as u32,
                    self.scratch.as_mut_ptr().cast(),
                    len,
                    &mut returned,
                )
            };
            if status == STATUS_INFO_LENGTH_MISMATCH {
                let next_len = (returned as usize).max(self.scratch.len().saturating_mul(2));
                if next_len == 0 || next_len > 4 * 1024 * 1024 {
                    return None;
                }
                self.scratch.resize(next_len, 0);
                continue;
            }
            if status < 0 || returned == 0 || (returned as usize) > self.scratch.len() {
                return None;
            }
            let processors = parse_ppm_distribution(&self.scratch[..returned as usize])?;
            return Some(PpmGroupSnapshot { group, processors });
        }
        None
    }

    /// Samples effective CPU frequency (MHz) from PPM state hit deltas across all processor
    /// groups, or falls back to average OS-reported `current_mhz` when valid.
    fn sample(&mut self) -> Option<u32> {
        if !self.enabled {
            return None;
        }
        // SAFETY: Win32 processor group count query requires no pointers.
        let group_count = unsafe { GetActiveProcessorGroupCount() }.max(1);
        let mut all_power_info = Vec::new();
        let mut ref_mhz_by_group_proc = Vec::new();
        for g in 0..group_count {
            let Some(group_power) = Self::query_group_power_info(g, group_count) else {
                self.prev.clear();
                return None;
            };
            for p in &group_power {
                if p.max_mhz > 0 {
                    ref_mhz_by_group_proc.push((g, p.number, p.max_mhz));
                }
            }
            all_power_info.extend(group_power);
        }

        let mut curr_groups = Vec::with_capacity(group_count as usize);
        let mut all_groups_ok = true;
        for g in 0..group_count {
            if let Some(snap) = self.query_group_distribution(g) {
                curr_groups.push(snap);
            } else {
                all_groups_ok = false;
                break;
            }
        }

        let had_prev = !self.prev.is_empty();
        let effective = if all_groups_ok && had_prev {
            compute_ppm_effective_mhz(&self.prev, &curr_groups, &ref_mhz_by_group_proc)
        } else {
            None
        };
        if all_groups_ok {
            self.prev = curr_groups;
        } else {
            self.prev.clear();
        }
        if effective.is_some() {
            return effective;
        }
        if !had_prev {
            return None;
        }

        // Post-priming zero-hit interval or missed PPM snapshot: fall back to average OS-reported CurrentMhz.
        let mut sum = 0u64;
        let mut count = 0u64;
        for p in &all_power_info {
            if p.current_mhz > 0 {
                sum = sum.saturating_add(u64::from(p.current_mhz));
                count += 1;
            }
        }
        if count > 0 {
            let avg = (sum as f64 / count as f64).round();
            if (1.0..=u32::MAX as f64).contains(&avg) {
                return Some(avg as u32);
            }
        }
        None
    }
}

pub(crate) fn parse_ppm_distribution(buf: &[u8]) -> Option<Vec<PpmProcessorStates>> {
    if buf.len() < 4 {
        return None;
    }
    let proc_count = u32::from_le_bytes(buf[0..4].try_into().ok()?) as usize;
    if proc_count == 0 || proc_count > 4096 {
        return None;
    }
    let offsets_end = 4usize.checked_add(proc_count.checked_mul(4)?)?;
    if offsets_end > buf.len() {
        return None;
    }
    let mut out = Vec::with_capacity(proc_count);
    for i in 0..proc_count {
        let off_pos = 4 + i * 4;
        let offset = u32::from_le_bytes(buf[off_pos..off_pos + 4].try_into().ok()?) as usize;
        let header_end = offset.checked_add(8)?;
        if header_end > buf.len() {
            return None;
        }
        let proc_num = u32::from_le_bytes(buf[offset..offset + 4].try_into().ok()?);
        let state_count = u32::from_le_bytes(buf[offset + 4..offset + 8].try_into().ok()?) as usize;
        if state_count > 1024 {
            return None;
        }
        let hit_size = size_of::<SystemProcessorPerformanceHitcount>();
        let states_end = header_end.checked_add(state_count.checked_mul(hit_size)?)?;
        if states_end > buf.len() {
            return None;
        }
        let mut states = Vec::with_capacity(state_count);
        for s in 0..state_count {
            let pos = header_end + s * hit_size;
            let hits = u64::from_le_bytes(buf[pos..pos + 8].try_into().ok()?);
            let pct_freq = buf[pos + 8];
            states.push((hits, pct_freq));
        }
        out.push((proc_num, states));
    }
    Some(out)
}

fn compute_ppm_effective_mhz(
    prev_groups: &[PpmGroupSnapshot],
    curr_groups: &[PpmGroupSnapshot],
    ref_mhz_by_group_proc: &[(u16, u32, u32)],
) -> Option<u32> {
    if prev_groups.is_empty() || prev_groups.len() != curr_groups.len() {
        return None;
    }
    let mut weighted_mhz = 0.0f64;
    let mut total_hits = 0u128;

    for curr_g in curr_groups {
        let prev_g = prev_groups.iter().find(|g| g.group == curr_g.group)?;
        if prev_g.processors.len() != curr_g.processors.len() {
            return None;
        }
        for (proc_num, curr_states) in &curr_g.processors {
            let (_, prev_states) = prev_g.processors.iter().find(|(p, _)| p == proc_num)?;
            let &(_, _, ref_mhz) = ref_mhz_by_group_proc
                .iter()
                .find(|&&(g, p, _)| g == curr_g.group && p == *proc_num)?;
            if ref_mhz == 0 || prev_states.len() != curr_states.len() {
                return None;
            }
            // Verify state table stability and non-decreasing hit counters for this processor.
            // Note: PercentFrequency == 0 hits MUST be included in the denominator because
            // Windows 10 encodes fractional performance using 0% / 255% state pairs.
            let mut proc_weighted = 0.0f64;
            let mut proc_hits = 0u128;
            for (&(prev_hits, prev_pct), &(curr_hits, curr_pct)) in
                prev_states.iter().zip(curr_states.iter())
            {
                if prev_pct != curr_pct {
                    return None;
                }
                let delta = u128::from(curr_hits.checked_sub(prev_hits)?);
                if delta > 0 {
                    let state_mhz = f64::from(ref_mhz) * (f64::from(curr_pct) / 100.0);
                    proc_weighted += (delta as f64) * state_mhz;
                    proc_hits = proc_hits.saturating_add(delta);
                }
            }
            if proc_hits > 0 {
                weighted_mhz += proc_weighted;
                total_hits = total_hits.saturating_add(proc_hits);
            }
        }
    }

    if total_hits == 0 || !weighted_mhz.is_finite() {
        return None;
    }
    let avg = (weighted_mhz / total_hits as f64).round();
    if !(1.0..=u32::MAX as f64).contains(&avg) {
        return None;
    }
    Some(avg as u32)
}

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
/// `use_utility` is enabled) and live effective frequency via Windows PPM per-processor
/// performance distribution (paired with each logical processor's `ProcessorInformation` reference
/// clock), falling back to PDH `Processor Frequency` or static registry base clock.
pub(crate) struct CpuCollector {
    pdh_lib: HMODULE,
    query: *mut c_void,
    time_counter: *mut c_void,
    utility_counter: *mut c_void,
    freq_counter: *mut c_void,
    ppm: PpmFrequencyTracker,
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
            freq_counter: std::ptr::null_mut(),
            ppm: PpmFrequencyTracker::new(),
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
        self.freq_counter = std::ptr::null_mut();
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
            let mut freq_counter: *mut c_void = std::ptr::null_mut();
            if add_fn(
                query,
                w!("\\Processor Information(_Total)\\Processor Frequency"),
                0,
                &mut freq_counter,
            ) != 0
                || freq_counter.is_null()
            {
                freq_counter = std::ptr::null_mut();
            }
            self.query = query;
            self.time_counter = time_counter;
            self.utility_counter = utility_counter;
            self.freq_counter = freq_counter;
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
            || self.freq_counter.is_null();
        if missing_required
            && self
                .last_init_attempt
                .is_none_or(|t| t.elapsed() >= PDH_REINIT_BACKOFF)
        {
            self.init_pdh();
        }
        let ppm_mhz = self.ppm.sample();
        let (ppm_live_mhz, ppm_is_live) = ppm_mhz.map_or((base_mhz, false), |mhz| (mhz, true));

        let (Some(collect), Some(get_val)) = (self.collect_fn, self.get_val_fn) else {
            return match fallback_pct.filter(|v| v.is_finite()) {
                Some(pct) => {
                    let clamped = pct.clamp(0.0, 100.0);
                    CpuSample {
                        percent: Some(clamped),
                        time_percent: Some(clamped),
                        live_mhz: ppm_live_mhz,
                        cpu_mhz_is_live: ppm_is_live,
                        source: CpuSource::NtFallback,
                    }
                }
                None => CpuSample {
                    percent: None,
                    time_percent: None,
                    live_mhz: ppm_live_mhz,
                    cpu_mhz_is_live: ppm_is_live,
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
                        live_mhz: ppm_live_mhz,
                        cpu_mhz_is_live: ppm_is_live,
                        source: CpuSource::NtFallback,
                    }
                }
                None => CpuSample {
                    percent: None,
                    time_percent: None,
                    live_mhz: ppm_live_mhz,
                    cpu_mhz_is_live: ppm_is_live,
                    source: CpuSource::Pending,
                },
            };
        }
        // SAFETY: query and counters are open PDH handles owned by CpuCollector.
        if unsafe { collect(self.query) } != 0 {
            self.primed = false;
            return self
                .pdh_state
                .resolve(None, None, fallback_pct, ppm_live_mhz, ppm_is_live);
        }
        if !self.primed {
            self.primed = true;
            return self
                .pdh_state
                .resolve(None, None, fallback_pct, ppm_live_mhz, ppm_is_live);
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

        let (live_mhz, cpu_mhz_is_live) = if let Some(mhz) = ppm_mhz {
            (mhz, true)
        } else if !self.freq_counter.is_null() {
            let mut freq_val = PdhFmtCounterValue::default();
            // SAFETY: freq_val is writable PdhFmtCounterValue.
            let freq_ok = unsafe {
                get_val(
                    self.freq_counter,
                    PDH_FMT_DOUBLE,
                    std::ptr::null_mut(),
                    &mut freq_val,
                )
            } == 0
                && is_valid_pdh_status(freq_val.status);
            if freq_ok && freq_val.double_value.is_finite() && freq_val.double_value > 0.0 {
                let rounded = freq_val.double_value.round();
                if (1.0..=u32::MAX as f64).contains(&rounded) {
                    (rounded as u32, true)
                } else {
                    (base_mhz, false)
                }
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
#[cfg(test)]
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
    fn live_frequency_reads_pdh_frequency_fallback_and_hysteresis() {
        unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
            0
        }
        unsafe extern "system" fn read(
            counter: *mut c_void,
            _flags: u32,
            _: *mut u32,
            value: *mut PdhFmtCounterValue,
        ) -> u32 {
            // SAFETY: sample passes a valid tag pointer and writable PdhFmtCounterValue.
            unsafe {
                (*value).status = 0;
                (*value).double_value = match *(counter.cast::<u8>()) {
                    1 => 100.0,
                    2 => 4500.0,
                    _ => unreachable!(),
                };
            }
            0
        }
        let mut tags = [1u8, 2u8];
        let mut cpu = CpuCollector {
            pdh_lib: HMODULE::default(),
            query: std::ptr::dangling_mut::<c_void>(),
            time_counter: (&raw mut tags[0]).cast::<c_void>(),
            utility_counter: (&raw mut tags[0]).cast::<c_void>(),
            freq_counter: (&raw mut tags[1]).cast::<c_void>(),
            ppm: PpmFrequencyTracker::disabled(),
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
                        // freq_counter reads MHz directly without PDH_FMT_NOCAP100
                        assert_eq!(flags & 0x8000, 0);
                        (*value).double_value = 3600.0;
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
            freq_counter: (&raw mut tags[2]).cast::<c_void>(),
            ppm: PpmFrequencyTracker::disabled(),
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
    fn missing_freq_counter_triggers_reinit_after_backoff() {
        let handle = std::ptr::dangling_mut::<c_void>();
        let mut cpu = CpuCollector {
            pdh_lib: HMODULE::default(),
            query: handle,
            time_counter: handle,
            utility_counter: handle,
            freq_counter: std::ptr::null_mut(),
            ppm: PpmFrequencyTracker::disabled(),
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
        if cpu.freq_counter.is_null() {
            assert!(!sample.cpu_mhz_is_live);
        }
    }

    #[test]
    fn ppm_effective_frequency_handles_hybrid_cores_turbo_and_resets() {
        assert_eq!(size_of::<ProcessorPowerInfo>(), 24);
        assert_eq!(size_of::<SystemProcessorPerformanceHitcount>(), 16);

        // Hybrid 12 P-threads (ref 2600 MHz @ 200% = 5200 MHz) + 8 E-threads (ref 2100 MHz @ 200% = 4200 MHz).
        // Hit-weighted average across equal hits per thread: (12 * 5200 + 8 * 4200) / 20 = 4800 MHz.
        let mut prev_procs = Vec::new();
        let mut curr_procs = Vec::new();
        let mut refs = Vec::new();
        for p in 0..12u32 {
            prev_procs.push((p, vec![(100, 100), (50, 200)]));
            curr_procs.push((p, vec![(100, 100), (150, 200)]));
            refs.push((0u16, p, 2600));
        }
        for e in 12..20u32 {
            prev_procs.push((e, vec![(100, 100), (50, 200)]));
            curr_procs.push((e, vec![(100, 100), (150, 200)]));
            refs.push((0u16, e, 2100));
        }
        let prev = vec![PpmGroupSnapshot {
            group: 0,
            processors: prev_procs,
        }];
        let curr = vec![PpmGroupSnapshot {
            group: 0,
            processors: curr_procs,
        }];
        assert_eq!(compute_ppm_effective_mhz(&prev, &curr, &refs), Some(4800));

        // Zero delta hits -> None (no division by zero).
        assert_eq!(compute_ppm_effective_mhz(&curr, &curr, &refs), None);

        // Counter decrease / reset -> None.
        assert_eq!(compute_ppm_effective_mhz(&curr, &prev, &refs), None);

        // Legal turbo > 100% (3200 MHz * 170% = 5440 MHz) across multi-group processors.
        let prev_mg = vec![
            PpmGroupSnapshot {
                group: 0,
                processors: vec![(0, vec![(10, 170)])],
            },
            PpmGroupSnapshot {
                group: 1,
                processors: vec![(0, vec![(20, 170)])],
            },
        ];
        let curr_mg = vec![
            PpmGroupSnapshot {
                group: 0,
                processors: vec![(0, vec![(110, 170)])],
            },
            PpmGroupSnapshot {
                group: 1,
                processors: vec![(0, vec![(120, 170)])],
            },
        ];
        let refs_mg = vec![(0, 0, 3200), (1, 0, 3200)];
        assert_eq!(
            compute_ppm_effective_mhz(&prev_mg, &curr_mg, &refs_mg),
            Some(5440)
        );

        // Windows 10 0%/255% two-state encoding: 0% hits MUST count in the denominator.
        // Ref 3000 MHz: 80 hits @ 0% + 20 hits @ 255% (7650 MHz) => 1530 MHz (NOT 7650 MHz).
        let prev_zero = vec![PpmGroupSnapshot {
            group: 0,
            processors: vec![(0, vec![(10, 0), (5, 255)])],
        }];
        let curr_zero = vec![PpmGroupSnapshot {
            group: 0,
            processors: vec![(0, vec![(90, 0), (25, 255)])],
        }];
        assert_eq!(
            compute_ppm_effective_mhz(&prev_zero, &curr_zero, &[(0, 0, 3000)]),
            Some(1530)
        );

        // Partial group mismatch -> None (must not report partial-CPU frequency).
        let partial_curr = vec![curr_mg[0].clone()];
        assert_eq!(
            compute_ppm_effective_mhz(&prev_mg, &partial_curr, &refs_mg),
            None
        );
    }

    #[test]
    fn parse_ppm_distribution_decodes_valid_buffer_and_rejects_truncated() {
        // 1 processor (proc_num=3), 2 states: (hits=100, pct=100), (hits=250, pct=200)
        let mut buf = Vec::new();
        buf.extend_from_slice(&1u32.to_le_bytes()); // ProcessorCount = 1
        buf.extend_from_slice(&8u32.to_le_bytes()); // Offsets[0] = 8
        buf.extend_from_slice(&3u32.to_le_bytes()); // ProcessorNumber = 3
        buf.extend_from_slice(&2u32.to_le_bytes()); // StateCount = 2
        // State 0 (16 bytes)
        buf.extend_from_slice(&100i64.to_le_bytes());
        buf.push(100u8);
        buf.extend_from_slice(&[0u8; 7]);
        // State 1 (16 bytes)
        buf.extend_from_slice(&250i64.to_le_bytes());
        buf.push(200u8);
        buf.extend_from_slice(&[0u8; 7]);

        let parsed = parse_ppm_distribution(&buf).expect("valid PPM buffer");
        assert_eq!(parsed, vec![(3, vec![(100, 100), (250, 200)])]);
        assert!(parse_ppm_distribution(&buf[..buf.len() - 1]).is_none());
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
