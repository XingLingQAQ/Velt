//! CPU usage and estimated frequency across all processor groups.

use std::collections::{BTreeMap, BTreeSet};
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
use windows::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, PROCESSOR_GROUP_INFO, RelationGroup,
    SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
use windows::Win32::System::Threading::{GetActiveProcessorCount, GetActiveProcessorGroupCount};
use windows::core::{PCWSTR, s, w};

use crate::decode_utf16_nul;

const SYSTEM_PROCESSOR_PERFORMANCE_DISTRIBUTION: u32 = 100;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xc0000004_u32 as i32;
const PROCESSOR_INFORMATION_EX: POWER_INFORMATION_LEVEL = POWER_INFORMATION_LEVEL(46);

const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
const PDH_FMT_NOCAP100: u32 = 0x0000_8000;
const PDH_MORE_DATA: u32 = 0x8000_07D2;
const MAX_PDH_ARRAY_BYTES: usize = 4 * 1024 * 1024;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CpuId {
    pub group: u16,
    pub processor: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CpuFrequencyReferences {
    pub by_cpu: BTreeMap<CpuId, u32>,
    /// Populated only when `by_cpu` covers all active logical processors and every
    /// processor shares the exact same non-zero reference frequency.
    pub common_mhz: Option<u32>,
}

impl CpuFrequencyReferences {
    pub(crate) fn from_entries(entries: impl IntoIterator<Item = (CpuId, u32)>) -> Option<Self> {
        let mut by_cpu = BTreeMap::new();
        let mut common_mhz: Option<u32> = None;
        let mut all_equal = true;

        for (id, max_mhz) in entries {
            if max_mhz == 0 || by_cpu.insert(id, max_mhz).is_some() {
                return None;
            }
            match common_mhz {
                None => common_mhz = Some(max_mhz),
                Some(first) if first != max_mhz => all_equal = false,
                Some(_) => {}
            }
        }
        if by_cpu.is_empty() {
            return None;
        }
        Some(Self {
            by_cpu,
            common_mhz: if all_equal { common_mhz } else { None },
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActiveCpuTopology {
    pub group_masks: Vec<u64>,
}

impl ActiveCpuTopology {
    pub(crate) fn from_masks(group_masks: Vec<u64>) -> Option<Self> {
        if group_masks.is_empty() || group_masks.contains(&0) {
            return None;
        }
        Some(Self { group_masks })
    }

    #[cfg(test)]
    pub(crate) fn from_references(refs: &CpuFrequencyReferences) -> Option<Self> {
        let max_group = refs.by_cpu.keys().map(|id| id.group).max()?;
        let mut masks = vec![0u64; usize::from(max_group) + 1];
        for id in refs.by_cpu.keys() {
            if id.processor >= 64 {
                return None;
            }
            masks[usize::from(id.group)] |= 1u64 << id.processor;
        }
        Self::from_masks(masks)
    }

    pub(crate) fn group_count(&self) -> u16 {
        self.group_masks.len() as u16
    }

    pub(crate) fn active_count(&self) -> usize {
        self.group_masks
            .iter()
            .map(|m| m.count_ones() as usize)
            .sum()
    }

    pub(crate) fn contains(&self, id: CpuId) -> bool {
        self.group_masks
            .get(usize::from(id.group))
            .is_some_and(|&mask| id.processor < 64 && (mask & (1u64 << id.processor)) != 0)
    }
}

fn query_active_topology() -> Option<ActiveCpuTopology> {
    let mut len = 0u32;
    // SAFETY: Probe call with null buffer queries required byte length.
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationGroup, None, &mut len) };
    if len == 0 || (len as usize) > MAX_PDH_ARRAY_BYTES {
        return None;
    }
    let align = align_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>().max(align_of::<u64>());
    let struct_size = size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
    let u64_count = (len as usize).div_ceil(size_of::<u64>()).max(1);
    let mut buf = vec![0u64; u64_count];
    let mut call_len = u32::try_from(buf.len().saturating_mul(size_of::<u64>())).ok()?;
    // SAFETY: buf is 8-byte aligned and provides `call_len` writable bytes.
    if unsafe {
        GetLogicalProcessorInformationEx(
            RelationGroup,
            Some(
                buf.as_mut_ptr()
                    .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>(),
            ),
            &mut call_len,
        )
    }
    .is_err()
    {
        return None;
    }
    let valid_len = (call_len as usize).min(buf.len().saturating_mul(size_of::<u64>()));
    let base_ptr = buf.as_ptr().cast::<u8>();
    let base_addr = base_ptr as usize;
    let mut offset = 0usize;
    while offset.saturating_add(struct_size) <= valid_len {
        if !(base_addr + offset).is_multiple_of(align) {
            return None;
        }
        // SAFETY: offset is aligned to `align` and has at least `struct_size` readable bytes.
        let info = unsafe {
            &*(base_ptr
                .add(offset)
                .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>())
        };
        let entry_size = info.Size as usize;
        if entry_size < struct_size || offset.saturating_add(entry_size) > valid_len {
            break;
        }
        if info.Relationship == RelationGroup {
            // SAFETY: Relationship == RelationGroup selects the Group union member.
            let group_rel = unsafe { &info.Anonymous.Group };
            let active_groups = usize::from(group_rel.ActiveGroupCount);
            if active_groups == 0 {
                return None;
            }
            let group_info_ptr = group_rel.GroupInfo.as_ptr();
            let info_addr = group_info_ptr as usize;
            let needed_bytes = active_groups.checked_mul(size_of::<PROCESSOR_GROUP_INFO>())?;
            if info_addr < base_addr
                || info_addr
                    .checked_sub(base_addr)?
                    .checked_add(needed_bytes)?
                    > offset + entry_size
            {
                return None;
            }
            let mut masks = Vec::with_capacity(active_groups);
            for g in 0..active_groups {
                // SAFETY: g < active_groups and bounds verified against entry_size; read_unaligned avoids alignment UB.
                let gi = unsafe { std::ptr::read_unaligned(group_info_ptr.add(g)) };
                masks.push(gi.ActiveProcessorMask as u64);
            }
            return ActiveCpuTopology::from_masks(masks);
        }
        offset += entry_size;
    }
    None
}

#[derive(Clone, Debug, Default)]
struct CpuPowerSnapshot {
    topology: Option<ActiveCpuTopology>,
    references: Option<CpuFrequencyReferences>,
    reported_current_mhz: Option<u32>,
}

fn build_references_for_topology(
    topology: &ActiveCpuTopology,
    per_group_power: &[(u16, Vec<ProcessorPowerInfo>)],
) -> Option<CpuFrequencyReferences> {
    if per_group_power.len() != topology.group_masks.len() {
        return None;
    }
    let expected_total = topology.active_count();
    let mut ref_entries = Vec::with_capacity(expected_total);
    for (g, group_power) in per_group_power {
        for p in group_power {
            let proc_u8 = u8::try_from(p.number).ok()?;
            let id = CpuId {
                group: *g,
                processor: proc_u8,
            };
            if !topology.contains(id) || p.max_mhz == 0 {
                return None;
            }
            ref_entries.push((id, p.max_mhz));
        }
    }
    if ref_entries.len() != expected_total {
        return None;
    }
    CpuFrequencyReferences::from_entries(ref_entries).filter(|r| r.by_cpu.len() == expected_total)
}

/// Queries per-logical-processor power info for `group`.
/// Single-group systems use `ProcessorInformation`; multi-group systems use
/// `ProcessorInformationEx` (46) with the `u16` group number input so each group's
/// logical processors are queried explicitly without assuming legacy concatenation.
fn query_group_power_info(
    group: u16,
    group_count: u16,
) -> Option<(usize, Vec<ProcessorPowerInfo>)> {
    // SAFETY: Win32 processor count query requires no pointers.
    let count = unsafe { GetActiveProcessorCount(group) } as usize;
    if count == 0 || count > 64 {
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
    Some((count, info))
}

fn query_cpu_power_snapshot() -> CpuPowerSnapshot {
    let topology = query_active_topology();
    let group_count = topology.as_ref().map_or_else(
        // SAFETY: Win32 processor group count query requires no pointers.
        || unsafe { GetActiveProcessorGroupCount() }.max(1),
        ActiveCpuTopology::group_count,
    );
    let mut per_group_power = Vec::with_capacity(usize::from(group_count));
    let mut current_sum = 0u64;
    let mut current_count = 0u64;
    let mut all_groups_ok = true;

    for g in 0..group_count {
        let Some((_active_count, group_power)) = query_group_power_info(g, group_count) else {
            all_groups_ok = false;
            continue;
        };
        for p in &group_power {
            if p.current_mhz > 0 {
                current_sum = current_sum.saturating_add(u64::from(p.current_mhz));
                current_count += 1;
            }
        }
        per_group_power.push((g, group_power));
    }

    let references = if all_groups_ok {
        topology
            .as_ref()
            .and_then(|topo| build_references_for_topology(topo, &per_group_power))
    } else {
        None
    };

    let reported_current_mhz = if current_count > 0 {
        let avg = (current_sum as f64 / current_count as f64).round();
        if (1.0..=u32::MAX as f64).contains(&avg) {
            Some(avg as u32)
        } else {
            None
        }
    } else {
        None
    };

    CpuPowerSnapshot {
        topology,
        references,
        reported_current_mhz,
    }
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
/// Returns ONLY pure distribution hit-delta estimates (never mixes in OS-reported `CurrentMhz`).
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

    fn reset(&mut self) {
        self.prev.clear();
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
                if next_len == 0 || next_len > MAX_PDH_ARRAY_BYTES {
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

    /// Samples pure PPM state hit-delta effective frequency (MHz) across all processor groups.
    /// Keeps baseline `prev` updated every tick so fallback has fresh 1-tick deltas.
    fn sample_distribution(&mut self, references: Option<&CpuFrequencyReferences>) -> Option<u32> {
        if !self.enabled {
            return None;
        }
        let Some(refs) = references else {
            self.prev.clear();
            return None;
        };
        // SAFETY: Win32 processor group count query requires no pointers.
        let group_count = unsafe { GetActiveProcessorGroupCount() }.max(1);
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
            compute_ppm_effective_mhz(&self.prev, &curr_groups, &refs.by_cpu)
        } else {
            None
        };
        if all_groups_ok {
            self.prev = curr_groups;
        } else {
            self.prev.clear();
        }
        effective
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
    ref_mhz_by_cpu: &BTreeMap<CpuId, u32>,
) -> Option<u32> {
    if ref_mhz_by_cpu.is_empty() || prev_groups.is_empty() || prev_groups.len() != curr_groups.len()
    {
        return None;
    }

    // Validate that `prev_groups` covers the exact set of active CPUs in `ref_mhz_by_cpu`
    // with no duplicates or missing logical processors.
    let mut prev_seen = BTreeSet::new();
    for prev_g in prev_groups {
        for (proc_num, _) in &prev_g.processors {
            let proc_u8 = u8::try_from(*proc_num).ok()?;
            let id = CpuId {
                group: prev_g.group,
                processor: proc_u8,
            };
            if !ref_mhz_by_cpu.contains_key(&id) || !prev_seen.insert(id) {
                return None;
            }
        }
    }
    if prev_seen.len() != ref_mhz_by_cpu.len() {
        return None;
    }

    let mut curr_seen = BTreeSet::new();
    let mut weighted_mhz = 0.0f64;
    let mut total_hits = 0u128;

    for curr_g in curr_groups {
        let prev_g = prev_groups.iter().find(|g| g.group == curr_g.group)?;
        if prev_g.processors.len() != curr_g.processors.len() {
            return None;
        }
        for (proc_num, curr_states) in &curr_g.processors {
            let (_, prev_states) = prev_g.processors.iter().find(|(p, _)| p == proc_num)?;
            let proc_u8 = u8::try_from(*proc_num).ok()?;
            let id = CpuId {
                group: curr_g.group,
                processor: proc_u8,
            };
            if !curr_seen.insert(id) {
                return None;
            }
            let &ref_mhz = ref_mhz_by_cpu.get(&id)?;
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

    if curr_seen.len() != ref_mhz_by_cpu.len() || total_hits == 0 || !weighted_mhz.is_finite() {
        return None;
    }
    let avg = (weighted_mhz / total_hits as f64).round();
    if !(1.0..=u32::MAX as f64).contains(&avg) {
        return None;
    }
    Some(avg as u32)
}

/// Identifies which frequency source produced the current CPU frequency reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CpuFrequencySource {
    PdhPerProcessorPerformance,
    PdhTotalPerformance,
    PpmDistribution,
    PowerCurrentReported,
    PdhFrequencyReported,
    StaticReference,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CpuFrequencyReading {
    pub mhz: u32,
    pub is_live: bool,
    pub source: CpuFrequencySource,
}

/// Resolves CPU frequency strictly by source priority:
/// 1. Per-logical-processor PDH `% Processor Performance` × own reference MHz (`is_live = true`)
/// 2. Homogeneous-only PDH `_Total` `% Processor Performance` × common reference MHz (`is_live = true`)
/// 3. PPM performance distribution hit-delta estimate (`is_live = true`)
/// 4. OS-reported PDH `Processor Frequency` (`is_live = false`)
/// 5. OS-reported `ProcessorPowerInfo::current_mhz` (`is_live = false`)
/// 6. Static registry `base_mhz` / Unavailable (`is_live = false`)
pub(crate) fn resolve_cpu_frequency(
    per_proc_perf_mhz: Option<u32>,
    total_perf_mhz: Option<u32>,
    ppm_dist_mhz: Option<u32>,
    power_current_mhz: Option<u32>,
    pdh_freq_mhz: Option<u32>,
    base_mhz: u32,
) -> CpuFrequencyReading {
    if let Some(mhz) = per_proc_perf_mhz.filter(|&v| v > 0) {
        return CpuFrequencyReading {
            mhz,
            is_live: true,
            source: CpuFrequencySource::PdhPerProcessorPerformance,
        };
    }
    if let Some(mhz) = total_perf_mhz.filter(|&v| v > 0) {
        return CpuFrequencyReading {
            mhz,
            is_live: true,
            source: CpuFrequencySource::PdhTotalPerformance,
        };
    }
    if let Some(mhz) = ppm_dist_mhz.filter(|&v| v > 0) {
        return CpuFrequencyReading {
            mhz,
            is_live: true,
            source: CpuFrequencySource::PpmDistribution,
        };
    }
    if let Some(mhz) = pdh_freq_mhz.filter(|&v| v > 0) {
        return CpuFrequencyReading {
            mhz,
            is_live: false,
            source: CpuFrequencySource::PdhFrequencyReported,
        };
    }
    if let Some(mhz) = power_current_mhz.filter(|&v| v > 0) {
        return CpuFrequencyReading {
            mhz,
            is_live: false,
            source: CpuFrequencySource::PowerCurrentReported,
        };
    }
    if base_mhz > 0 {
        CpuFrequencyReading {
            mhz: base_mhz,
            is_live: false,
            source: CpuFrequencySource::StaticReference,
        }
    } else {
        CpuFrequencyReading {
            mhz: 0,
            is_live: false,
            source: CpuFrequencySource::Unavailable,
        }
    }
}

/// Parses a `\Processor Information(*)` instance name of the exact form `"<group>,<proc>"`.
/// Returns `None` for aggregate instances (`"_Total"`, `"0,_Total"`) or malformed strings.
pub(crate) fn parse_processor_instance_name(name: &str) -> Option<CpuId> {
    let (group_s, proc_s) = name.split_once(',')?;
    if group_s.is_empty()
        || proc_s.is_empty()
        || !group_s.bytes().all(|b| b.is_ascii_digit())
        || !proc_s.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let group = group_s.parse::<u16>().ok()?;
    let processor = proc_s.parse::<u8>().ok()?;
    Some(CpuId { group, processor })
}

fn is_processor_aggregate_instance(name: &str) -> bool {
    name == "_Total" || name.ends_with(",_Total")
}

/// Computes arithmetic-mean CPU frequency across ALL active logical processors by multiplying
/// each processor's own `% Processor Performance` by its own `ProcessorPowerInfo::max_mhz`.
/// Rejects duplicate IDs, unknown IDs, partial coverage, non-finite/negative values, and all-zero
/// intervals (no execution data). Preserves valid partial-zero readings in the denominator.
pub(crate) fn compute_per_processor_perf_mhz(
    samples: &[(CpuId, f64)],
    references: &CpuFrequencyReferences,
) -> Option<u32> {
    if references.by_cpu.is_empty() || samples.len() != references.by_cpu.len() {
        return None;
    }
    let mut seen = BTreeSet::new();
    let mut sum_mhz = 0.0f64;
    let mut any_positive = false;

    for &(id, perf_pct) in samples {
        if !perf_pct.is_finite() || perf_pct < 0.0 {
            return None;
        }
        let &ref_mhz = references.by_cpu.get(&id)?;
        if ref_mhz == 0 || !seen.insert(id) {
            return None;
        }
        let mhz = f64::from(ref_mhz) * (perf_pct / 100.0);
        if !mhz.is_finite() {
            return None;
        }
        if mhz > 0.0 {
            any_positive = true;
        }
        sum_mhz += mhz;
    }

    if seen.len() != references.by_cpu.len() || !any_positive || !sum_mhz.is_finite() {
        return None;
    }
    let avg = (sum_mhz / references.by_cpu.len() as f64).round();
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
    /// True only when `live_mhz` came from a verified dynamic execution-basis frequency source
    /// (per-core/total PDH `% Processor Performance` or PPM distribution); false when it fell
    /// back to OS-reported nominal/policy frequency (`Processor Frequency` / `CurrentMhz`),
    /// static registry `base_mhz`, or is unavailable.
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
#[derive(Clone, Copy, Default)]
struct PdhFmtCounterValue {
    status: u32,
    double_value: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PdhFmtCounterValueItemW {
    name: *const u16,
    value: PdhFmtCounterValue,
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
type PdhGetFormattedCounterArrayWFn = unsafe extern "system" fn(
    counter: *mut c_void,
    format: u32,
    buffer_size: *mut u32,
    item_count: *mut u32,
    items: *mut PdhFmtCounterValueItemW,
) -> u32;
type PdhRemoveCounterFn = unsafe extern "system" fn(counter: *mut c_void) -> u32;
type PdhCloseQueryFn = unsafe extern "system" fn(query: *mut c_void) -> u32;

const PDH_REINIT_BACKOFF: Duration = Duration::from_secs(10);
const PDH_RECOVERY_THRESHOLD: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PdhReadOutcome<T> {
    Value(T),
    /// Counter API succeeded, but the current sample had no usable data (e.g. zero execution delta
    /// or hybrid CPU without common reference). Do not treat the PDH handle as broken.
    NoData,
    /// PDH API call or counter CStatus failed; consecutive failures trigger in-place counter recovery.
    ApiError,
}

impl<T> PdhReadOutcome<T> {
    fn value(self) -> Option<T> {
        match self {
            Self::Value(v) => Some(v),
            Self::NoData | Self::ApiError => None,
        }
    }
}

/// Queries CPU utilization (`% Processor Time` by default, or `% Processor Utility` when
/// `use_utility` is enabled) and live effective frequency via per-logical-processor PDH
/// `% Processor Performance` paired with each processor's `ProcessorInformation` reference MHz
/// (with safe homogeneous `_Total`, PPM distribution, OS-reported, and static fallbacks).
pub(crate) struct CpuCollector {
    pdh_lib: HMODULE,
    query: *mut c_void,
    time_counter: *mut c_void,
    utility_counter: *mut c_void,
    perf_counter: *mut c_void,
    perf_total_counter: *mut c_void,
    freq_counter: *mut c_void,
    ppm: PpmFrequencyTracker,
    use_utility: bool,
    add_fn: Option<PdhAddEnglishCounterWFn>,
    collect_fn: Option<PdhCollectQueryDataFn>,
    get_val_fn: Option<PdhGetFormattedCounterValueFn>,
    get_array_fn: Option<PdhGetFormattedCounterArrayWFn>,
    remove_fn: Option<PdhRemoveCounterFn>,
    close_fn: Option<PdhCloseQueryFn>,
    perf_array_buf: Vec<u64>,
    last_topology: Option<ActiveCpuTopology>,
    last_references: Option<CpuFrequencyReferences>,
    power_snapshot_override: Option<CpuPowerSnapshot>,
    #[cfg(test)]
    single_group_override: Option<bool>,
    primed: bool,
    pdh_state: CpuPdhState,
    last_init_attempt: Option<Instant>,
    consecutive_collect_failures: u8,
    time_fail_streak: u8,
    utility_fail_streak: u8,
    perf_array_fail_streak: u8,
    perf_total_fail_streak: u8,
    freq_fail_streak: u8,
    time_use_zero_total: bool,
    utility_use_zero_total: bool,
    perf_total_use_zero_total: bool,
    freq_use_zero_total: bool,
    last_per_proc_nodata: bool,
    last_total_perf_nodata: bool,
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
            perf_total_counter: std::ptr::null_mut(),
            freq_counter: std::ptr::null_mut(),
            ppm: PpmFrequencyTracker::new(),
            use_utility: false,
            add_fn: None,
            collect_fn: None,
            get_val_fn: None,
            get_array_fn: None,
            remove_fn: None,
            close_fn: None,
            perf_array_buf: Vec::new(),
            last_topology: None,
            last_references: None,
            power_snapshot_override: None,
            #[cfg(test)]
            single_group_override: None,
            primed: false,
            pdh_state: CpuPdhState::default(),
            last_init_attempt: None,
            consecutive_collect_failures: 0,
            time_fail_streak: 0,
            utility_fail_streak: 0,
            perf_array_fail_streak: 0,
            perf_total_fail_streak: 0,
            freq_fail_streak: 0,
            time_use_zero_total: false,
            utility_use_zero_total: false,
            perf_total_use_zero_total: false,
            freq_use_zero_total: false,
            last_per_proc_nodata: false,
            last_total_perf_nodata: false,
        };
        collector.init_pdh();
        collector
    }

    fn is_single_group(&self) -> bool {
        #[cfg(test)]
        if let Some(v) = self.single_group_override {
            return v;
        }
        if let Some(topo) = &self.last_topology {
            return topo.group_count() == 1;
        }
        // SAFETY: Win32 processor group count query requires no pointers.
        unsafe { GetActiveProcessorGroupCount() }.max(1) == 1
    }

    /// Adds a `_Total` counter, optionally preferring `0,_Total` on confirmed single-group
    /// systems when `_Total` either failed to add or previously failed at runtime (e.g.
    /// `PDH_CSTATUS_NO_INSTANCE`). Returns `(handle, used_zero_total)`.
    fn add_total_counter_with_fallback(
        add_fn: PdhAddEnglishCounterWFn,
        query: *mut c_void,
        primary: PCWSTR,
        single_group_fallback: PCWSTR,
        single_group: bool,
        prefer_zero_total: bool,
    ) -> (*mut c_void, bool) {
        let try_path = |path: PCWSTR| -> *mut c_void {
            let mut counter: *mut c_void = std::ptr::null_mut();
            // SAFETY: `query` is an open PDH query handle and `add_fn` is PdhAddEnglishCounterW.
            if unsafe { add_fn(query, path, 0, &mut counter) } == 0 && !counter.is_null() {
                counter
            } else {
                std::ptr::null_mut()
            }
        };

        if single_group && prefer_zero_total {
            let c = try_path(single_group_fallback);
            if !c.is_null() {
                return (c, true);
            }
            let c = try_path(primary);
            return (c, false);
        }

        let c = try_path(primary);
        if !c.is_null() {
            return (c, false);
        }
        if single_group {
            let c = try_path(single_group_fallback);
            if !c.is_null() {
                return (c, true);
            }
        }
        (std::ptr::null_mut(), false)
    }

    fn reset_failure_streaks(&mut self) {
        self.consecutive_collect_failures = 0;
        self.time_fail_streak = 0;
        self.utility_fail_streak = 0;
        self.perf_array_fail_streak = 0;
        self.perf_total_fail_streak = 0;
        self.freq_fail_streak = 0;
        self.last_per_proc_nodata = false;
        self.last_total_perf_nodata = false;
    }

    /// Removes a counter handle from the query via `PdhRemoveCounter`.
    /// Returns `true` only if the slot was already null or `PdhRemoveCounter` succeeded.
    /// Never clears `*slot` when removal is unavailable or fails, preventing leaked counters.
    fn remove_counter_handle(
        remove_fn: Option<PdhRemoveCounterFn>,
        slot: &mut *mut c_void,
    ) -> bool {
        if slot.is_null() {
            return true;
        }
        let Some(remove) = remove_fn else {
            return false;
        };
        // SAFETY: `*slot` is an open counter handle owned by `self.query`.
        if unsafe { remove(*slot) } == 0 {
            *slot = std::ptr::null_mut();
            true
        } else {
            false
        }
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
        self.perf_total_counter = std::ptr::null_mut();
        self.freq_counter = std::ptr::null_mut();
        self.add_fn = None;
        self.collect_fn = None;
        self.get_val_fn = None;
        self.get_array_fn = None;
        self.remove_fn = None;
        self.close_fn = None;
        self.primed = false;
        self.reset_failure_streaks();

        if self.pdh_lib.is_invalid() || self.pdh_lib.0.is_null() {
            // SAFETY: dynamically loading pdh.dll for CPU time/utility and frequency telemetry.
            let Ok(lib) = (unsafe { LoadLibraryW(w!("pdh.dll")) }) else {
                return;
            };
            self.pdh_lib = lib;
        }
        let lib = self.pdh_lib;
        let single_group = self.is_single_group();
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
            let get_array_fn: Option<PdhGetFormattedCounterArrayWFn> =
                GetProcAddress(lib, s!("PdhGetFormattedCounterArrayW"))
                    .map(|f| std::mem::transmute(f));
            let remove_fn: Option<PdhRemoveCounterFn> =
                GetProcAddress(lib, s!("PdhRemoveCounter")).map(|f| std::mem::transmute(f));

            let mut query: *mut c_void = std::ptr::null_mut();
            if open_fn(PCWSTR::null(), 0, &mut query) != 0 || query.is_null() {
                return;
            }
            let add_counter = |path: PCWSTR| -> *mut c_void {
                let mut counter: *mut c_void = std::ptr::null_mut();
                if add_fn(query, path, 0, &mut counter) != 0 || counter.is_null() {
                    std::ptr::null_mut()
                } else {
                    counter
                }
            };

            let (time_counter, time_zero) = Self::add_total_counter_with_fallback(
                add_fn,
                query,
                w!("\\Processor Information(_Total)\\% Processor Time"),
                w!("\\Processor Information(0,_Total)\\% Processor Time"),
                single_group,
                single_group && self.time_use_zero_total,
            );
            let (utility_counter, util_zero) = Self::add_total_counter_with_fallback(
                add_fn,
                query,
                w!("\\Processor Information(_Total)\\% Processor Utility"),
                w!("\\Processor Information(0,_Total)\\% Processor Utility"),
                single_group,
                single_group && self.utility_use_zero_total,
            );
            let perf_counter = if get_array_fn.is_some() {
                add_counter(w!("\\Processor Information(*)\\% Processor Performance"))
            } else {
                std::ptr::null_mut()
            };
            let (perf_total_counter, perf_total_zero) = Self::add_total_counter_with_fallback(
                add_fn,
                query,
                w!("\\Processor Information(_Total)\\% Processor Performance"),
                w!("\\Processor Information(0,_Total)\\% Processor Performance"),
                single_group,
                single_group && self.perf_total_use_zero_total,
            );
            let (freq_counter, freq_zero) = Self::add_total_counter_with_fallback(
                add_fn,
                query,
                w!("\\Processor Information(_Total)\\Processor Frequency"),
                w!("\\Processor Information(0,_Total)\\Processor Frequency"),
                single_group,
                single_group && self.freq_use_zero_total,
            );

            if time_counter.is_null()
                && utility_counter.is_null()
                && perf_counter.is_null()
                && perf_total_counter.is_null()
                && freq_counter.is_null()
            {
                let _ = close_fn(query);
                return;
            }
            self.query = query;
            self.time_counter = time_counter;
            self.utility_counter = utility_counter;
            self.perf_counter = perf_counter;
            self.perf_total_counter = perf_total_counter;
            self.freq_counter = freq_counter;
            self.time_use_zero_total = time_zero;
            self.utility_use_zero_total = util_zero;
            self.perf_total_use_zero_total = perf_total_zero;
            self.freq_use_zero_total = freq_zero;
            self.add_fn = Some(add_fn);
            self.collect_fn = Some(collect_fn);
            self.get_val_fn = Some(get_val_fn);
            self.get_array_fn = get_array_fn;
            self.remove_fn = remove_fn;
            self.close_fn = Some(close_fn);
            self.primed = false;
        }
    }

    /// Attempts to attach missing individual PDH counters to an existing healthy query
    /// without closing the query or resetting `primed` for already-working counters.
    fn retry_missing_counters(&mut self) {
        self.last_init_attempt = Some(Instant::now());
        if self.query.is_null() {
            return;
        }
        let Some(add_fn) = self.add_fn else {
            return;
        };
        let query = self.query;
        let single_group = self.is_single_group();
        // SAFETY: `query` is an open PDH query handle and `add_fn` is PdhAddEnglishCounterW.
        let try_add = |path: PCWSTR| -> *mut c_void {
            let mut counter: *mut c_void = std::ptr::null_mut();
            if unsafe { add_fn(query, path, 0, &mut counter) } != 0 || counter.is_null() {
                std::ptr::null_mut()
            } else {
                counter
            }
        };
        if self.time_counter.is_null() {
            let (c, used_zero) = Self::add_total_counter_with_fallback(
                add_fn,
                query,
                w!("\\Processor Information(_Total)\\% Processor Time"),
                w!("\\Processor Information(0,_Total)\\% Processor Time"),
                single_group,
                single_group && self.time_use_zero_total,
            );
            self.time_counter = c;
            self.time_use_zero_total = used_zero;
            self.time_fail_streak = 0;
        }
        if self.utility_counter.is_null() {
            let (c, used_zero) = Self::add_total_counter_with_fallback(
                add_fn,
                query,
                w!("\\Processor Information(_Total)\\% Processor Utility"),
                w!("\\Processor Information(0,_Total)\\% Processor Utility"),
                single_group,
                single_group && self.utility_use_zero_total,
            );
            self.utility_counter = c;
            self.utility_use_zero_total = used_zero;
            self.utility_fail_streak = 0;
        }
        if self.perf_counter.is_null() && self.get_array_fn.is_some() {
            self.perf_counter = try_add(w!("\\Processor Information(*)\\% Processor Performance"));
            self.perf_array_fail_streak = 0;
        }
        if self.perf_total_counter.is_null() {
            let (c, used_zero) = Self::add_total_counter_with_fallback(
                add_fn,
                query,
                w!("\\Processor Information(_Total)\\% Processor Performance"),
                w!("\\Processor Information(0,_Total)\\% Processor Performance"),
                single_group,
                single_group && self.perf_total_use_zero_total,
            );
            self.perf_total_counter = c;
            self.perf_total_use_zero_total = used_zero;
            self.perf_total_fail_streak = 0;
        }
        if self.freq_counter.is_null() {
            let (c, used_zero) = Self::add_total_counter_with_fallback(
                add_fn,
                query,
                w!("\\Processor Information(_Total)\\Processor Frequency"),
                w!("\\Processor Information(0,_Total)\\Processor Frequency"),
                single_group,
                single_group && self.freq_use_zero_total,
            );
            self.freq_counter = c;
            self.freq_use_zero_total = used_zero;
            self.freq_fail_streak = 0;
        }
    }

    fn read_per_processor_perf_mhz(
        &mut self,
        references: &CpuFrequencyReferences,
    ) -> PdhReadOutcome<u32> {
        let Some(get_array) = self.get_array_fn else {
            return PdhReadOutcome::NoData;
        };
        if self.perf_counter.is_null() || references.by_cpu.is_empty() {
            return PdhReadOutcome::NoData;
        }

        let format = PDH_FMT_DOUBLE | PDH_FMT_NOCAP100;
        let mut buf_size = 0u32;
        let mut item_count = 0u32;
        // SAFETY: Probe call with null items buffer queries required byte size.
        let probe_status = unsafe {
            get_array(
                self.perf_counter,
                format,
                &mut buf_size,
                &mut item_count,
                std::ptr::null_mut(),
            )
        };
        if probe_status != PDH_MORE_DATA
            || buf_size == 0
            || (buf_size as usize) > MAX_PDH_ARRAY_BYTES
        {
            return PdhReadOutcome::ApiError;
        }

        let mut final_bytes = 0usize;
        let mut final_count = 0usize;
        for attempt in 0..3 {
            let need_u64 = (buf_size as usize).div_ceil(size_of::<u64>()).max(1);
            if self.perf_array_buf.len() < need_u64 {
                self.perf_array_buf.resize(need_u64, 0);
            }
            let cap_bytes = self.perf_array_buf.len().saturating_mul(size_of::<u64>());
            let Ok(mut call_size) = u32::try_from(cap_bytes) else {
                return PdhReadOutcome::ApiError;
            };
            let mut call_count = 0u32;
            // SAFETY: perf_array_buf is 8-byte aligned and provides call_size writable bytes.
            let status = unsafe {
                get_array(
                    self.perf_counter,
                    format,
                    &mut call_size,
                    &mut call_count,
                    self.perf_array_buf.as_mut_ptr().cast(),
                )
            };
            if status == PDH_MORE_DATA {
                if attempt == 2 || call_size == 0 || (call_size as usize) > MAX_PDH_ARRAY_BYTES {
                    return PdhReadOutcome::ApiError;
                }
                buf_size = call_size;
                continue;
            }
            if status != 0 || call_count == 0 {
                return PdhReadOutcome::ApiError;
            }
            final_bytes = cap_bytes.min(call_size as usize);
            final_count = call_count as usize;
            break;
        }

        let item_size = size_of::<PdhFmtCounterValueItemW>();
        let Some(items_bytes) = final_count.checked_mul(item_size) else {
            return PdhReadOutcome::ApiError;
        };
        if items_bytes == 0 || items_bytes > final_bytes {
            return PdhReadOutcome::ApiError;
        }

        let buf_start = self.perf_array_buf.as_ptr() as usize;
        let Some(buf_end) = buf_start.checked_add(final_bytes) else {
            return PdhReadOutcome::ApiError;
        };
        let items_ptr = self
            .perf_array_buf
            .as_ptr()
            .cast::<PdhFmtCounterValueItemW>();

        let mut samples = Vec::with_capacity(references.by_cpu.len());
        for i in 0..final_count {
            // SAFETY: i < final_count and final_count * item_size <= final_bytes <= perf_array_buf byte len.
            let item = unsafe { *items_ptr.add(i) };
            let Some(name) = decode_bounded_utf16_ptr(item.name, buf_start, buf_end) else {
                return PdhReadOutcome::ApiError;
            };
            if is_processor_aggregate_instance(&name) {
                continue;
            }
            let Some(id) = parse_processor_instance_name(&name) else {
                return PdhReadOutcome::ApiError;
            };
            if !is_valid_pdh_status(item.value.status) {
                return PdhReadOutcome::ApiError;
            }
            samples.push((id, item.value.double_value));
        }

        match compute_per_processor_perf_mhz(&samples, references) {
            Some(mhz) => PdhReadOutcome::Value(mhz),
            None => PdhReadOutcome::NoData,
        }
    }

    fn read_total_perf_mhz(
        &self,
        get_val: PdhGetFormattedCounterValueFn,
        references: &CpuFrequencyReferences,
    ) -> PdhReadOutcome<u32> {
        let Some(common_mhz) = references.common_mhz else {
            return PdhReadOutcome::NoData;
        };
        if self.perf_total_counter.is_null() {
            return PdhReadOutcome::NoData;
        }
        let mut val = PdhFmtCounterValue::default();
        // SAFETY: val is writable PdhFmtCounterValue and perf_total_counter is an open PDH handle.
        let ok = unsafe {
            get_val(
                self.perf_total_counter,
                PDH_FMT_DOUBLE | PDH_FMT_NOCAP100,
                std::ptr::null_mut(),
                &mut val,
            )
        } == 0
            && is_valid_pdh_status(val.status);
        if !ok {
            return PdhReadOutcome::ApiError;
        }
        let (mhz, valid) = compute_live_mhz_checked(common_mhz, val.double_value);
        if valid {
            PdhReadOutcome::Value(mhz)
        } else {
            PdhReadOutcome::NoData
        }
    }

    fn read_pdh_reported_freq_mhz(
        &self,
        get_val: PdhGetFormattedCounterValueFn,
    ) -> PdhReadOutcome<u32> {
        if self.freq_counter.is_null() {
            return PdhReadOutcome::NoData;
        }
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
        if !freq_ok {
            return PdhReadOutcome::ApiError;
        }
        if freq_val.double_value.is_finite() && freq_val.double_value > 0.0 {
            let rounded = freq_val.double_value.round();
            if (1.0..=u32::MAX as f64).contains(&rounded) {
                return PdhReadOutcome::Value(rounded as u32);
            }
        }
        PdhReadOutcome::NoData
    }

    pub fn sample(&mut self, base_mhz: u32, fallback_pct: Option<f32>) -> CpuSample {
        let power = self
            .power_snapshot_override
            .clone()
            .unwrap_or_else(query_cpu_power_snapshot);

        // Distinguish real active processor topology changes from transient Power API failures.
        // Same topology + transient `references == None` reuses the last valid reference map
        // without resetting PPM baselines or PDH priming.
        let mut topology_changed_to_multigroup = false;
        let effective_references = match (&self.last_topology, &power.topology) {
            (Some(prev), Some(curr)) if prev == curr => {
                if let Some(refs) = &power.references {
                    self.last_references = Some(refs.clone());
                }
                self.last_references.clone()
            }
            (Some(_), Some(curr)) => {
                self.ppm.reset();
                self.primed = false;
                if curr.group_count() > 1 {
                    topology_changed_to_multigroup = true;
                }
                self.last_topology = Some(curr.clone());
                self.last_references = power.references.clone();
                self.last_references.clone()
            }
            (None, Some(curr)) => {
                if curr.group_count() > 1 {
                    topology_changed_to_multigroup = true;
                }
                self.last_topology = Some(curr.clone());
                self.last_references = power.references.clone();
                self.last_references.clone()
            }
            (_, None) => {
                // Topology could not be confirmed on this tick; never blindly reuse stale mappings.
                power.references.clone()
            }
        };

        // If topology transitioned to multi-group, immediately invalidate any single-group
        // `0,_Total` counter handles so group 0 is never reported as system-wide total.
        if topology_changed_to_multigroup
            && (self.time_use_zero_total
                || self.utility_use_zero_total
                || self.perf_total_use_zero_total
                || self.freq_use_zero_total)
        {
            let remove_fn = self.remove_fn;
            let mut all_removed = true;
            if self.time_use_zero_total {
                all_removed &= Self::remove_counter_handle(remove_fn, &mut self.time_counter);
                self.time_use_zero_total = false;
            }
            if self.utility_use_zero_total {
                all_removed &= Self::remove_counter_handle(remove_fn, &mut self.utility_counter);
                self.utility_use_zero_total = false;
            }
            if self.perf_total_use_zero_total {
                all_removed &= Self::remove_counter_handle(remove_fn, &mut self.perf_total_counter);
                self.perf_total_use_zero_total = false;
            }
            if self.freq_use_zero_total {
                all_removed &= Self::remove_counter_handle(remove_fn, &mut self.freq_counter);
                self.freq_use_zero_total = false;
            }
            if all_removed {
                self.retry_missing_counters();
            } else {
                self.init_pdh();
            }
        }

        let missing_core =
            self.collect_fn.is_none() || self.get_val_fn.is_none() || self.query.is_null();
        let query_broken =
            missing_core || self.consecutive_collect_failures >= PDH_RECOVERY_THRESHOLD;
        let active_util_missing = if self.use_utility {
            self.utility_counter.is_null()
        } else {
            self.time_counter.is_null()
        };
        let perf_array_missing = self.get_array_fn.is_some() && self.perf_counter.is_null();
        let hybrid_refs = effective_references
            .as_ref()
            .is_some_and(|r| r.common_mhz.is_none());
        let per_proc_unavailable = self.perf_counter.is_null() || self.last_per_proc_nodata;
        let perf_total_missing =
            per_proc_unavailable && !hybrid_refs && self.perf_total_counter.is_null();
        let total_perf_unavailable =
            self.perf_total_counter.is_null() || hybrid_refs || self.last_total_perf_nodata;
        let freq_needed_missing =
            self.freq_counter.is_null() && per_proc_unavailable && total_perf_unavailable;
        let any_counter_unhealthy = self.time_fail_streak >= PDH_RECOVERY_THRESHOLD
            || self.utility_fail_streak >= PDH_RECOVERY_THRESHOLD
            || self.perf_array_fail_streak >= PDH_RECOVERY_THRESHOLD
            || self.perf_total_fail_streak >= PDH_RECOVERY_THRESHOLD
            || self.freq_fail_streak >= PDH_RECOVERY_THRESHOLD;

        let needs_recovery = query_broken
            || active_util_missing
            || perf_array_missing
            || perf_total_missing
            || freq_needed_missing
            || any_counter_unhealthy;

        if needs_recovery
            && self
                .last_init_attempt
                .is_none_or(|t| t.elapsed() >= PDH_REINIT_BACKOFF)
        {
            if query_broken {
                self.init_pdh();
            } else {
                let single_group = self.is_single_group();
                let remove_fn = self.remove_fn;
                let mut remove_ok = true;
                if self.time_fail_streak >= PDH_RECOVERY_THRESHOLD {
                    if Self::remove_counter_handle(remove_fn, &mut self.time_counter) {
                        self.time_fail_streak = 0;
                        if single_group {
                            self.time_use_zero_total = !self.time_use_zero_total;
                        }
                    } else {
                        remove_ok = false;
                    }
                }
                if self.utility_fail_streak >= PDH_RECOVERY_THRESHOLD {
                    if Self::remove_counter_handle(remove_fn, &mut self.utility_counter) {
                        self.utility_fail_streak = 0;
                        if single_group {
                            self.utility_use_zero_total = !self.utility_use_zero_total;
                        }
                    } else {
                        remove_ok = false;
                    }
                }
                if self.perf_array_fail_streak >= PDH_RECOVERY_THRESHOLD {
                    if Self::remove_counter_handle(remove_fn, &mut self.perf_counter) {
                        self.perf_array_fail_streak = 0;
                    } else {
                        remove_ok = false;
                    }
                }
                if self.perf_total_fail_streak >= PDH_RECOVERY_THRESHOLD {
                    if Self::remove_counter_handle(remove_fn, &mut self.perf_total_counter) {
                        self.perf_total_fail_streak = 0;
                        if single_group {
                            self.perf_total_use_zero_total = !self.perf_total_use_zero_total;
                        }
                    } else {
                        remove_ok = false;
                    }
                }
                if self.freq_fail_streak >= PDH_RECOVERY_THRESHOLD {
                    if Self::remove_counter_handle(remove_fn, &mut self.freq_counter) {
                        self.freq_fail_streak = 0;
                        if single_group {
                            self.freq_use_zero_total = !self.freq_use_zero_total;
                        }
                    } else {
                        remove_ok = false;
                    }
                }
                if remove_ok {
                    self.retry_missing_counters();
                } else {
                    self.init_pdh();
                }
            }
        }

        // Keep PPM baseline advancing every tick so fallback has fresh 1-tick deltas.
        let ppm_dist_mhz = self.ppm.sample_distribution(effective_references.as_ref());

        let (Some(collect), Some(get_val)) = (self.collect_fn, self.get_val_fn) else {
            let freq = resolve_cpu_frequency(
                None,
                None,
                ppm_dist_mhz,
                power.reported_current_mhz,
                None,
                base_mhz,
            );
            return match fallback_pct.filter(|v| v.is_finite()) {
                Some(pct) => {
                    let clamped = pct.clamp(0.0, 100.0);
                    CpuSample {
                        percent: Some(clamped),
                        time_percent: Some(clamped),
                        live_mhz: freq.mhz,
                        cpu_mhz_is_live: freq.is_live,
                        source: CpuSource::NtFallback,
                    }
                }
                None => CpuSample {
                    percent: None,
                    time_percent: None,
                    live_mhz: freq.mhz,
                    cpu_mhz_is_live: freq.is_live,
                    source: CpuSource::Pending,
                },
            };
        };
        if self.query.is_null() {
            let freq = resolve_cpu_frequency(
                None,
                None,
                ppm_dist_mhz,
                power.reported_current_mhz,
                None,
                base_mhz,
            );
            return self
                .pdh_state
                .resolve(None, None, fallback_pct, freq.mhz, freq.is_live);
        }

        // SAFETY: query and counters are open PDH handles owned by CpuCollector.
        if unsafe { collect(self.query) } != 0 {
            self.primed = false;
            self.consecutive_collect_failures = self.consecutive_collect_failures.saturating_add(1);
            let freq = resolve_cpu_frequency(
                None,
                None,
                ppm_dist_mhz,
                power.reported_current_mhz,
                None,
                base_mhz,
            );
            return self
                .pdh_state
                .resolve(None, None, fallback_pct, freq.mhz, freq.is_live);
        }
        self.consecutive_collect_failures = 0;
        if !self.primed {
            self.primed = true;
            // During PDH priming, do not emit static OS-reported CurrentMhz before PDH
            // performance counters have their first valid two-sample delta.
            let freq = resolve_cpu_frequency(None, None, ppm_dist_mhz, None, None, base_mhz);
            return self
                .pdh_state
                .resolve(None, None, fallback_pct, freq.mhz, freq.is_live);
        }

        let read_util_counter = |counter: *mut c_void, is_utility: bool| -> PdhReadOutcome<f32> {
            if counter.is_null() {
                return PdhReadOutcome::NoData;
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
                return PdhReadOutcome::ApiError;
            }
            let validated = if is_utility {
                validate_cpu_utility(val.double_value)
            } else {
                validate_cpu_time(val.double_value)
            };
            match validated {
                Some(v) => PdhReadOutcome::Value(v),
                None => PdhReadOutcome::NoData,
            }
        };

        let time_outcome = read_util_counter(self.time_counter, false);
        match time_outcome {
            PdhReadOutcome::ApiError => {
                self.time_fail_streak = self.time_fail_streak.saturating_add(1);
            }
            _ => self.time_fail_streak = 0,
        }
        let utility_outcome = read_util_counter(self.utility_counter, true);
        match utility_outcome {
            PdhReadOutcome::ApiError => {
                self.utility_fail_streak = self.utility_fail_streak.saturating_add(1);
            }
            _ => self.utility_fail_streak = 0,
        }
        let time_pct = time_outcome.value();
        let utility_pct = utility_outcome.value();
        let preferred_pdh = if self.use_utility {
            utility_pct.map(|v| (v, CpuSource::PdhUtility))
        } else {
            time_pct.map(|v| (v, CpuSource::PdhTime))
        };

        let per_proc_outcome = match effective_references.as_ref() {
            Some(refs) => self.read_per_processor_perf_mhz(refs),
            None => PdhReadOutcome::NoData,
        };
        match per_proc_outcome {
            PdhReadOutcome::Value(_) => {
                self.perf_array_fail_streak = 0;
                self.last_per_proc_nodata = false;
            }
            PdhReadOutcome::NoData => {
                self.perf_array_fail_streak = 0;
                self.last_per_proc_nodata = true;
            }
            PdhReadOutcome::ApiError => {
                self.perf_array_fail_streak = self.perf_array_fail_streak.saturating_add(1);
                self.last_per_proc_nodata = true;
            }
        }
        let per_proc_perf_mhz = per_proc_outcome.value();

        let total_perf_mhz = if per_proc_perf_mhz.is_none() {
            let outcome = match effective_references.as_ref() {
                Some(refs) => self.read_total_perf_mhz(get_val, refs),
                None => PdhReadOutcome::NoData,
            };
            match outcome {
                PdhReadOutcome::Value(_) => {
                    self.perf_total_fail_streak = 0;
                    self.last_total_perf_nodata = false;
                }
                PdhReadOutcome::NoData => {
                    self.perf_total_fail_streak = 0;
                    self.last_total_perf_nodata = true;
                }
                PdhReadOutcome::ApiError => {
                    self.perf_total_fail_streak = self.perf_total_fail_streak.saturating_add(1);
                    self.last_total_perf_nodata = true;
                }
            }
            outcome.value()
        } else {
            self.last_total_perf_nodata = false;
            None
        };

        let pdh_freq_mhz =
            if per_proc_perf_mhz.is_none() && total_perf_mhz.is_none() && ppm_dist_mhz.is_none() {
                let outcome = self.read_pdh_reported_freq_mhz(get_val);
                match outcome {
                    PdhReadOutcome::ApiError => {
                        self.freq_fail_streak = self.freq_fail_streak.saturating_add(1);
                    }
                    _ => self.freq_fail_streak = 0,
                }
                outcome.value()
            } else {
                None
            };

        let freq = resolve_cpu_frequency(
            per_proc_perf_mhz,
            total_perf_mhz,
            ppm_dist_mhz,
            power.reported_current_mhz,
            pdh_freq_mhz,
            base_mhz,
        );

        self.pdh_state.resolve(
            preferred_pdh,
            time_pct,
            fallback_pct,
            freq.mhz,
            freq.is_live,
        )
    }
}

fn decode_bounded_utf16_ptr(
    name_ptr: *const u16,
    buf_start: usize,
    buf_end: usize,
) -> Option<String> {
    if name_ptr.is_null() {
        return None;
    }
    let addr = name_ptr as usize;
    if addr < buf_start || addr >= buf_end || !(addr - buf_start).is_multiple_of(align_of::<u16>())
    {
        return None;
    }
    let max_units = (buf_end - addr) / size_of::<u16>();
    // SAFETY: addr is within [buf_start, buf_end), 2-byte aligned, and max_units fits within buf_end.
    let slice = unsafe { std::slice::from_raw_parts(name_ptr, max_units) };
    let nul_pos = slice.iter().position(|&c| c == 0)?;
    String::from_utf16(&slice[..nul_pos]).ok()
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

/// Computes live MHz from `ref_mhz * (% Processor Performance / 100)` without capping
/// `% Processor Performance` at 100%. Returns `(ref_mhz, false)` if the result is unavailable,
/// non-finite, non-positive, or out of `u32` range.
pub(crate) fn compute_live_mhz_checked(ref_mhz: u32, perf_percent: f64) -> (u32, bool) {
    if ref_mhz == 0 || !perf_percent.is_finite() || perf_percent <= 0.0 {
        return (ref_mhz, false);
    }
    let scaled = (ref_mhz as f64) * (perf_percent / 100.0);
    if !scaled.is_finite() || scaled <= 0.0 {
        return (ref_mhz, false);
    }
    let rounded = scaled.round();
    if !(1.0..=u32::MAX as f64).contains(&rounded) {
        return (ref_mhz, false);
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

    fn test_cpu_collector() -> CpuCollector {
        CpuCollector {
            pdh_lib: HMODULE::default(),
            query: std::ptr::dangling_mut::<c_void>(),
            time_counter: std::ptr::null_mut(),
            utility_counter: std::ptr::null_mut(),
            perf_counter: std::ptr::null_mut(),
            perf_total_counter: std::ptr::null_mut(),
            freq_counter: std::ptr::null_mut(),
            ppm: PpmFrequencyTracker::disabled(),
            use_utility: false,
            add_fn: None,
            collect_fn: None,
            get_val_fn: None,
            get_array_fn: None,
            remove_fn: None,
            close_fn: None,
            perf_array_buf: Vec::new(),
            last_topology: None,
            last_references: None,
            power_snapshot_override: Some(CpuPowerSnapshot::default()),
            single_group_override: Some(true),
            primed: true,
            pdh_state: CpuPdhState::default(),
            last_init_attempt: Some(Instant::now()),
            consecutive_collect_failures: 0,
            time_fail_streak: 0,
            utility_fail_streak: 0,
            perf_array_fail_streak: 0,
            perf_total_fail_streak: 0,
            freq_fail_streak: 0,
            time_use_zero_total: false,
            utility_use_zero_total: false,
            perf_total_use_zero_total: false,
            freq_use_zero_total: false,
            last_per_proc_nodata: false,
            last_total_perf_nodata: false,
        }
    }

    fn snapshot_from_refs(
        refs: Option<CpuFrequencyReferences>,
        reported_current_mhz: Option<u32>,
    ) -> CpuPowerSnapshot {
        let topology = refs.as_ref().and_then(ActiveCpuTopology::from_references);
        CpuPowerSnapshot {
            topology,
            references: refs,
            reported_current_mhz,
        }
    }

    fn write_pdh_array(
        entries: &[(&str, u32, f64)],
        buffer_size: *mut u32,
        item_count: *mut u32,
        items: *mut PdhFmtCounterValueItemW,
    ) -> u32 {
        let item_size = size_of::<PdhFmtCounterValueItemW>();
        let items_bytes = entries.len() * item_size;
        let strings_u16: Vec<Vec<u16>> = entries
            .iter()
            .map(|(name, _, _)| name.encode_utf16().chain(std::iter::once(0)).collect())
            .collect();
        let strings_bytes: usize = strings_u16.iter().map(|s| s.len() * size_of::<u16>()).sum();
        let needed = (items_bytes + strings_bytes) as u32;

        // SAFETY: caller provides writable buffer_size and item_count pointers.
        unsafe {
            if items.is_null() || *buffer_size < needed {
                *buffer_size = needed;
                *item_count = 0;
                return PDH_MORE_DATA;
            }
            let base = items.cast::<u8>();
            let mut str_offset = items_bytes;
            for (idx, (_, status, val)) in entries.iter().enumerate() {
                let str_ptr = base.add(str_offset).cast::<u16>();
                let units = &strings_u16[idx];
                std::ptr::copy_nonoverlapping(units.as_ptr(), str_ptr, units.len());
                *items.add(idx) = PdhFmtCounterValueItemW {
                    name: str_ptr,
                    value: PdhFmtCounterValue {
                        status: *status,
                        double_value: *val,
                    },
                };
                str_offset += units.len() * size_of::<u16>();
            }
            *buffer_size = needed;
            *item_count = entries.len() as u32;
            0
        }
    }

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
    fn issue37_per_processor_perf_overrides_frozen_ppm_current_and_frequency() {
        assert_eq!(size_of::<PdhFmtCounterValue>(), 16);
        assert_eq!(size_of::<PdhFmtCounterValueItemW>(), 24);

        unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
            0
        }
        unsafe extern "system" fn read_val(
            counter: *mut c_void,
            flags: u32,
            _: *mut u32,
            value: *mut PdhFmtCounterValue,
        ) -> u32 {
            // SAFETY: test passes valid tag pointer and writable PdhFmtCounterValue.
            unsafe {
                (*value).status = 0;
                match *(counter.cast::<u8>()) {
                    1 => (*value).double_value = 35.0,
                    2 => {
                        assert_eq!(flags, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100);
                        (*value).double_value = 110.8;
                    }
                    3 => (*value).double_value = 4700.0,
                    _ => unreachable!(),
                }
            }
            0
        }
        unsafe extern "system" fn read_arr(
            _counter: *mut c_void,
            flags: u32,
            buffer_size: *mut u32,
            item_count: *mut u32,
            items: *mut PdhFmtCounterValueItemW,
        ) -> u32 {
            assert_eq!(flags, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100);
            let entries = [
                ("_Total", 0, 110.8),
                ("0,_Total", 0, 110.8),
                ("0,0", 0, 110.8),
                ("0,1", 0, 110.8),
            ];
            write_pdh_array(&entries, buffer_size, item_count, items)
        }

        let refs = CpuFrequencyReferences::from_entries([
            (
                CpuId {
                    group: 0,
                    processor: 0,
                },
                4700,
            ),
            (
                CpuId {
                    group: 0,
                    processor: 1,
                },
                4700,
            ),
        ])
        .unwrap();
        let mut tags = [1u8, 2, 3, 4];
        let mut cpu = test_cpu_collector();
        cpu.time_counter = (&raw mut tags[0]).cast();
        cpu.perf_total_counter = (&raw mut tags[1]).cast();
        cpu.freq_counter = (&raw mut tags[2]).cast();
        cpu.perf_counter = (&raw mut tags[3]).cast();
        cpu.collect_fn = Some(collect);
        cpu.get_val_fn = Some(read_val);
        cpu.get_array_fn = Some(read_arr);
        // Frozen OS-reported CurrentMhz = 4700
        cpu.power_snapshot_override = Some(snapshot_from_refs(Some(refs), Some(4700)));

        let sample = cpu.sample(4700, Some(30.0));
        assert_eq!(sample.live_mhz, 5208);
        assert!(sample.cpu_mhz_is_live);

        // Priority resolution unit check: per-core beats PPM=4700, CurrentMhz=4700, Freq=4700.
        let resolved = resolve_cpu_frequency(
            Some(5208),
            Some(5208),
            Some(4700),
            Some(4700),
            Some(4700),
            4700,
        );
        assert_eq!(resolved.mhz, 5208);
        assert_eq!(
            resolved.source,
            CpuFrequencySource::PdhPerProcessorPerformance
        );
    }

    #[test]
    fn issue37_homogeneous_total_fallback_and_hybrid_rejection() {
        unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
            0
        }
        unsafe extern "system" fn read_val(
            counter: *mut c_void,
            flags: u32,
            _: *mut u32,
            value: *mut PdhFmtCounterValue,
        ) -> u32 {
            // SAFETY: test passes valid tag pointer and writable PdhFmtCounterValue.
            unsafe {
                (*value).status = 0;
                match *(counter.cast::<u8>()) {
                    1 => (*value).double_value = 25.0,
                    2 => {
                        assert_eq!(flags, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100);
                        (*value).double_value = 110.8;
                    }
                    3 => (*value).double_value = 4700.0,
                    _ => unreachable!(),
                }
            }
            0
        }
        unsafe extern "system" fn failing_arr(
            _: *mut c_void,
            _: u32,
            _: *mut u32,
            _: *mut u32,
            _: *mut PdhFmtCounterValueItemW,
        ) -> u32 {
            1
        }

        // Homogeneous 16-thread 9800X3D: per-core array fails -> _Total * 4700 = 5208 MHz.
        let homo_refs = CpuFrequencyReferences::from_entries((0..16u8).map(|p| {
            (
                CpuId {
                    group: 0,
                    processor: p,
                },
                4700,
            )
        }))
        .unwrap();
        assert_eq!(homo_refs.common_mhz, Some(4700));

        let mut tags = [1u8, 2, 3, 4];
        let mut cpu = test_cpu_collector();
        cpu.time_counter = (&raw mut tags[0]).cast();
        cpu.perf_total_counter = (&raw mut tags[1]).cast();
        cpu.freq_counter = (&raw mut tags[2]).cast();
        cpu.perf_counter = (&raw mut tags[3]).cast();
        cpu.collect_fn = Some(collect);
        cpu.get_val_fn = Some(read_val);
        cpu.get_array_fn = Some(failing_arr);
        cpu.power_snapshot_override = Some(snapshot_from_refs(Some(homo_refs), Some(4700)));
        assert_eq!(cpu.sample(4700, Some(25.0)).live_mhz, 5208);

        // Hybrid P/E CPU: common_mhz is None -> MUST NOT approximate via _Total * avg_ref.
        let hybrid_refs = CpuFrequencyReferences::from_entries([
            (
                CpuId {
                    group: 0,
                    processor: 0,
                },
                3000,
            ),
            (
                CpuId {
                    group: 0,
                    processor: 1,
                },
                2000,
            ),
        ])
        .unwrap();
        assert_eq!(hybrid_refs.common_mhz, None);
        cpu.power_snapshot_override = Some(snapshot_from_refs(Some(hybrid_refs), None));
        // Topology change from 16 LPs -> 2 LPs triggers PDH re-prime on first tick,
        // then falls back to PDH Frequency (4700) rather than bogus _Total * 2500 (2770).
        let reprime = cpu.sample(2500, Some(25.0));
        assert_eq!(reprime.live_mhz, 2500);
        assert!(!reprime.cpu_mhz_is_live);
        assert_eq!(cpu.sample(2500, Some(25.0)).live_mhz, 4700);
    }

    #[test]
    fn issue34_hybrid_per_processor_math_and_multi_group_matching() {
        // 12 P-threads (2600 * 200% = 5200) + 8 E-threads (2100 * 200% = 4200) => 4800 MHz.
        let mut ref_entries = Vec::new();
        let mut samples = Vec::new();
        for p in 0..12u8 {
            let id = CpuId {
                group: 0,
                processor: p,
            };
            ref_entries.push((id, 2600));
            samples.push((id, 200.0));
        }
        for e in 12..20u8 {
            let id = CpuId {
                group: 0,
                processor: e,
            };
            ref_entries.push((id, 2100));
            samples.push((id, 200.0));
        }
        let refs = CpuFrequencyReferences::from_entries(ref_entries).unwrap();
        assert_eq!(compute_per_processor_perf_mhz(&samples, &refs), Some(4800));

        // Different performance percentages: mean(3000*150%, 2000*200%) = 4250, NOT 2500*175%=4375.
        let diff_refs = CpuFrequencyReferences::from_entries([
            (
                CpuId {
                    group: 0,
                    processor: 0,
                },
                3000,
            ),
            (
                CpuId {
                    group: 0,
                    processor: 1,
                },
                2000,
            ),
        ])
        .unwrap();
        let diff_samples = [
            (
                CpuId {
                    group: 0,
                    processor: 1,
                },
                200.0,
            ), // scrambled order
            (
                CpuId {
                    group: 0,
                    processor: 0,
                },
                150.0,
            ),
        ];
        assert_eq!(
            compute_per_processor_perf_mhz(&diff_samples, &diff_refs),
            Some(4250)
        );

        // Multi-group (>64 LP): scrambled "1,0", "0,63", "0,0"
        let mg_refs = CpuFrequencyReferences::from_entries([
            (
                CpuId {
                    group: 0,
                    processor: 0,
                },
                3200,
            ),
            (
                CpuId {
                    group: 0,
                    processor: 63,
                },
                3200,
            ),
            (
                CpuId {
                    group: 1,
                    processor: 0,
                },
                3200,
            ),
        ])
        .unwrap();
        let mg_samples = [
            (
                CpuId {
                    group: 1,
                    processor: 0,
                },
                170.0,
            ),
            (
                CpuId {
                    group: 0,
                    processor: 63,
                },
                170.0,
            ),
            (
                CpuId {
                    group: 0,
                    processor: 0,
                },
                170.0,
            ),
        ];
        assert_eq!(
            compute_per_processor_perf_mhz(&mg_samples, &mg_refs),
            Some(5440)
        );
    }

    #[test]
    fn instance_parsing_zero_handling_and_edge_cases() {
        assert_eq!(
            parse_processor_instance_name("0,0"),
            Some(CpuId {
                group: 0,
                processor: 0
            })
        );
        assert_eq!(
            parse_processor_instance_name("1,63"),
            Some(CpuId {
                group: 1,
                processor: 63
            })
        );
        assert_eq!(parse_processor_instance_name("_Total"), None);
        assert_eq!(parse_processor_instance_name("0,_Total"), None);
        assert_eq!(parse_processor_instance_name("0,1,2"), None);
        assert_eq!(parse_processor_instance_name("0,-1"), None);
        assert_eq!(parse_processor_instance_name("0, 1"), None);
        assert!(is_processor_aggregate_instance("_Total"));
        assert!(is_processor_aggregate_instance("1,_Total"));
        assert!(!is_processor_aggregate_instance("0,1"));

        let refs = CpuFrequencyReferences::from_entries([
            (
                CpuId {
                    group: 0,
                    processor: 0,
                },
                4000,
            ),
            (
                CpuId {
                    group: 0,
                    processor: 1,
                },
                4000,
            ),
        ])
        .unwrap();

        // Valid zero on one core stays in denominator: (4000 + 0) / 2 = 2000 (NOT 4000).
        assert_eq!(
            compute_per_processor_perf_mhz(
                &[
                    (
                        CpuId {
                            group: 0,
                            processor: 0
                        },
                        100.0
                    ),
                    (
                        CpuId {
                            group: 0,
                            processor: 1
                        },
                        0.0
                    ),
                ],
                &refs
            ),
            Some(2000)
        );
        // All-zero interval -> None (no execution data).
        assert_eq!(
            compute_per_processor_perf_mhz(
                &[
                    (
                        CpuId {
                            group: 0,
                            processor: 0
                        },
                        0.0
                    ),
                    (
                        CpuId {
                            group: 0,
                            processor: 1
                        },
                        0.0
                    ),
                ],
                &refs
            ),
            None
        );
        // Duplicate ID, partial coverage, NaN/Inf/negative -> None.
        assert_eq!(
            compute_per_processor_perf_mhz(
                &[
                    (
                        CpuId {
                            group: 0,
                            processor: 0
                        },
                        100.0
                    ),
                    (
                        CpuId {
                            group: 0,
                            processor: 0
                        },
                        100.0
                    ),
                ],
                &refs
            ),
            None
        );
        assert_eq!(
            compute_per_processor_perf_mhz(
                &[(
                    CpuId {
                        group: 0,
                        processor: 0
                    },
                    100.0
                )],
                &refs
            ),
            None
        );
        assert_eq!(
            compute_per_processor_perf_mhz(
                &[
                    (
                        CpuId {
                            group: 0,
                            processor: 0
                        },
                        f64::NAN
                    ),
                    (
                        CpuId {
                            group: 0,
                            processor: 1
                        },
                        100.0
                    ),
                ],
                &refs
            ),
            None
        );
        assert_eq!(
            compute_per_processor_perf_mhz(
                &[
                    (
                        CpuId {
                            group: 0,
                            processor: 0
                        },
                        -1.0
                    ),
                    (
                        CpuId {
                            group: 0,
                            processor: 1
                        },
                        100.0
                    ),
                ],
                &refs
            ),
            None
        );
    }

    #[test]
    fn partial_invalid_cstatus_and_bounded_utf16_decoding() {
        unsafe extern "system" fn bad_cstatus_arr(
            _: *mut c_void,
            _: u32,
            buffer_size: *mut u32,
            item_count: *mut u32,
            items: *mut PdhFmtCounterValueItemW,
        ) -> u32 {
            let entries = [("0,0", 0, 120.0), ("0,1", 0xC000_0BB9, 120.0)];
            write_pdh_array(&entries, buffer_size, item_count, items)
        }
        let refs = CpuFrequencyReferences::from_entries([
            (
                CpuId {
                    group: 0,
                    processor: 0,
                },
                4000,
            ),
            (
                CpuId {
                    group: 0,
                    processor: 1,
                },
                4000,
            ),
        ])
        .unwrap();
        let mut tag = 1u8;
        let mut cpu = test_cpu_collector();
        cpu.perf_counter = (&raw mut tag).cast();
        cpu.get_array_fn = Some(bad_cstatus_arr);
        assert_eq!(
            cpu.read_per_processor_perf_mhz(&refs),
            PdhReadOutcome::ApiError
        );

        // Bounded UTF-16: rejects out-of-bounds pointer and unterminated string.
        let buf = [b'0' as u16, b',' as u16, b'0' as u16];
        let start = buf.as_ptr() as usize;
        let end = start + size_of_val(&buf);
        assert_eq!(decode_bounded_utf16_ptr(buf.as_ptr(), start, end), None);
        assert_eq!(decode_bounded_utf16_ptr(std::ptr::null(), start, end), None);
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
        let mut cpu = test_cpu_collector();
        cpu.time_counter = (&raw mut tags[0]).cast::<c_void>();
        cpu.utility_counter = (&raw mut tags[0]).cast::<c_void>();
        cpu.freq_counter = (&raw mut tags[1]).cast::<c_void>();
        cpu.collect_fn = Some(collect);
        cpu.get_val_fn = Some(read);

        assert_eq!(
            cpu.sample(3000, Some(12.0)),
            CpuSample {
                percent: Some(100.0),
                time_percent: Some(100.0),
                live_mhz: 4500,
                cpu_mhz_is_live: false,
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
                cpu_mhz_is_live: false,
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
                cpu_mhz_is_live: false,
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
                        assert_eq!(flags & PDH_FMT_NOCAP100, 0);
                        (*value).double_value = 42.0;
                    }
                    2 => {
                        assert_ne!(flags & PDH_FMT_NOCAP100, 0);
                        (*value).double_value = 135.0;
                    }
                    3 => {
                        assert_eq!(flags & PDH_FMT_NOCAP100, 0);
                        (*value).double_value = 3600.0;
                    }
                    _ => unreachable!(),
                }
            }
            0
        }
        let mut tags = [1u8, 2, 3];
        let mut cpu = test_cpu_collector();
        cpu.time_counter = (&raw mut tags[0]).cast::<c_void>();
        cpu.utility_counter = (&raw mut tags[1]).cast::<c_void>();
        cpu.freq_counter = (&raw mut tags[2]).cast::<c_void>();
        cpu.use_utility = true;
        cpu.collect_fn = Some(collect);
        cpu.get_val_fn = Some(read);

        assert_eq!(
            cpu.sample(3000, Some(40.0)),
            CpuSample {
                percent: Some(100.0),
                time_percent: Some(42.0),
                live_mhz: 3600,
                cpu_mhz_is_live: false,
                source: CpuSource::PdhUtility,
            }
        );
    }

    #[test]
    fn pdh_state_hysteresis_and_validation() {
        let mut state = CpuPdhState::default();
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

        assert_eq!(compute_live_mhz_checked(3200, 170.0), (5440, true));
        assert_eq!(compute_live_mhz_checked(3200, f64::NAN), (3200, false));
        assert_eq!(compute_live_mhz_checked(3200, f64::INFINITY), (3200, false));
        assert_eq!(compute_live_mhz_checked(3200, -10.0), (3200, false));
        assert_eq!(compute_live_mhz_checked(3200, 0.0), (3200, false));
        assert_eq!(compute_live_mhz_checked(0, 150.0), (0, false));
        assert_eq!(compute_live_mhz_checked(3200, 1e12), (3200, false));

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
    fn missing_optional_freq_counter_does_not_reinit_healthy_query() {
        unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
            0
        }
        unsafe extern "system" fn read_val(
            counter: *mut c_void,
            _: u32,
            _: *mut u32,
            value: *mut PdhFmtCounterValue,
        ) -> u32 {
            // SAFETY: test passes valid tag pointer and writable PdhFmtCounterValue.
            unsafe {
                (*value).status = 0;
                (*value).double_value = match *(counter.cast::<u8>()) {
                    1 => 20.0,
                    2 => 105.0,
                    _ => unreachable!(),
                };
            }
            0
        }
        let mut tags = [1u8, 2];
        let mut cpu = test_cpu_collector();
        cpu.time_counter = (&raw mut tags[0]).cast();
        cpu.perf_total_counter = (&raw mut tags[1]).cast();
        cpu.freq_counter = std::ptr::null_mut(); // optional fallback missing
        cpu.collect_fn = Some(collect);
        cpu.get_val_fn = Some(read_val);
        cpu.last_init_attempt = Some(Instant::now() - PDH_REINIT_BACKOFF - Duration::from_secs(1));
        cpu.power_snapshot_override = Some(snapshot_from_refs(
            CpuFrequencyReferences::from_entries([(
                CpuId {
                    group: 0,
                    processor: 0,
                },
                4000,
            )]),
            None,
        ));

        let before = cpu.last_init_attempt;
        let sample = cpu.sample(4000, Some(20.0));
        assert_eq!(cpu.last_init_attempt, before);
        assert_eq!(sample.live_mhz, 4200);
        assert!(sample.cpu_mhz_is_live);
    }

    #[test]
    fn missing_util_counter_retries_without_repriming_healthy_perf_query() {
        unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
            0
        }
        unsafe extern "system" fn read_val(
            counter: *mut c_void,
            _: u32,
            _: *mut u32,
            value: *mut PdhFmtCounterValue,
        ) -> u32 {
            // SAFETY: test passes valid tag pointer and writable PdhFmtCounterValue.
            unsafe {
                (*value).status = 0;
                (*value).double_value = match *(counter.cast::<u8>()) {
                    2 => 110.8,
                    _ => unreachable!(),
                };
            }
            0
        }
        unsafe extern "system" fn add_fail(
            _: *mut c_void,
            _: PCWSTR,
            _: usize,
            _: *mut *mut c_void,
        ) -> u32 {
            1
        }
        let mut perf_tag = 2u8;
        let mut cpu = test_cpu_collector();
        cpu.time_counter = std::ptr::null_mut(); // utilization counter missing
        cpu.perf_total_counter = (&raw mut perf_tag).cast();
        cpu.add_fn = Some(add_fail);
        cpu.collect_fn = Some(collect);
        cpu.get_val_fn = Some(read_val);
        cpu.last_init_attempt = Some(Instant::now() - PDH_REINIT_BACKOFF - Duration::from_secs(1));
        cpu.power_snapshot_override = Some(snapshot_from_refs(
            CpuFrequencyReferences::from_entries([(
                CpuId {
                    group: 0,
                    processor: 0,
                },
                4700,
            )]),
            Some(4700),
        ));

        let sample = cpu.sample(4700, Some(33.5));
        assert!(cpu.primed, "healthy perf query must remain primed");
        assert_eq!(sample.live_mhz, 5208);
        assert!(sample.cpu_mhz_is_live);
        assert_eq!(sample.source, CpuSource::NtFallback);
        assert_eq!(sample.percent, Some(33.5));
    }

    #[test]
    fn ppm_effective_frequency_handles_hybrid_cores_turbo_and_resets() {
        assert_eq!(size_of::<ProcessorPowerInfo>(), 24);
        assert_eq!(size_of::<SystemProcessorPerformanceHitcount>(), 16);

        let mut prev_procs = Vec::new();
        let mut curr_procs = Vec::new();
        let mut refs = BTreeMap::new();
        for p in 0..12u8 {
            prev_procs.push((u32::from(p), vec![(100, 100), (50, 200)]));
            curr_procs.push((u32::from(p), vec![(100, 100), (150, 200)]));
            refs.insert(
                CpuId {
                    group: 0,
                    processor: p,
                },
                2600,
            );
        }
        for e in 12..20u8 {
            prev_procs.push((u32::from(e), vec![(100, 100), (50, 200)]));
            curr_procs.push((u32::from(e), vec![(100, 100), (150, 200)]));
            refs.insert(
                CpuId {
                    group: 0,
                    processor: e,
                },
                2100,
            );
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
        assert_eq!(compute_ppm_effective_mhz(&curr, &curr, &refs), None);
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
        let refs_mg = BTreeMap::from([
            (
                CpuId {
                    group: 0,
                    processor: 0,
                },
                3200,
            ),
            (
                CpuId {
                    group: 1,
                    processor: 0,
                },
                3200,
            ),
        ]);
        assert_eq!(
            compute_ppm_effective_mhz(&prev_mg, &curr_mg, &refs_mg),
            Some(5440)
        );

        // Windows 10 0%/255% two-state encoding: 0% hits MUST count in the denominator.
        let prev_zero = vec![PpmGroupSnapshot {
            group: 0,
            processors: vec![(0, vec![(10, 0), (5, 255)])],
        }];
        let curr_zero = vec![PpmGroupSnapshot {
            group: 0,
            processors: vec![(0, vec![(90, 0), (25, 255)])],
        }];
        let refs_zero = BTreeMap::from([(
            CpuId {
                group: 0,
                processor: 0,
            },
            3000,
        )]);
        assert_eq!(
            compute_ppm_effective_mhz(&prev_zero, &curr_zero, &refs_zero),
            Some(1530)
        );

        // Partial group mismatch -> None.
        let partial_curr = vec![curr_mg[0].clone()];
        assert_eq!(
            compute_ppm_effective_mhz(&prev_mg, &partial_curr, &refs_mg),
            None
        );

        // Missing logical processor within the same group -> None.
        let prev_partial_lp = vec![PpmGroupSnapshot {
            group: 0,
            processors: vec![(0, vec![(10, 120)])],
        }];
        let curr_partial_lp = vec![PpmGroupSnapshot {
            group: 0,
            processors: vec![(0, vec![(110, 120)])],
        }];
        let refs_two_lps = BTreeMap::from([
            (
                CpuId {
                    group: 0,
                    processor: 0,
                },
                3000,
            ),
            (
                CpuId {
                    group: 0,
                    processor: 1,
                },
                3000,
            ),
        ]);
        assert_eq!(
            compute_ppm_effective_mhz(&prev_partial_lp, &curr_partial_lp, &refs_two_lps),
            None
        );

        // Duplicate processor ID in snapshot -> None.
        let prev_dup = vec![PpmGroupSnapshot {
            group: 0,
            processors: vec![(0, vec![(10, 120)]), (0, vec![(10, 120)])],
        }];
        let curr_dup = vec![PpmGroupSnapshot {
            group: 0,
            processors: vec![(0, vec![(110, 120)]), (0, vec![(110, 120)])],
        }];
        assert_eq!(
            compute_ppm_effective_mhz(&prev_dup, &curr_dup, &refs_two_lps),
            None
        );
    }

    #[test]
    fn parse_ppm_distribution_decodes_valid_buffer_and_rejects_truncated() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&8u32.to_le_bytes());
        buf.extend_from_slice(&3u32.to_le_bytes());
        buf.extend_from_slice(&2u32.to_le_bytes());
        buf.extend_from_slice(&100i64.to_le_bytes());
        buf.push(100u8);
        buf.extend_from_slice(&[0u8; 7]);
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

    #[test]
    fn issue38_abi_layout_and_raw_ppm_bytes_with_64bit_hits() {
        assert_eq!(size_of::<PdhFmtCounterValue>(), 16);
        assert_eq!(align_of::<PdhFmtCounterValue>(), 8);
        assert_eq!(std::mem::offset_of!(PdhFmtCounterValue, double_value), 8);

        assert_eq!(size_of::<PdhFmtCounterValueItemW>(), 24);
        assert_eq!(align_of::<PdhFmtCounterValueItemW>(), 8);
        assert_eq!(std::mem::offset_of!(PdhFmtCounterValueItemW, value), 8);

        assert_eq!(size_of::<SystemProcessorPerformanceHitcount>(), 16);
        assert_eq!(
            std::mem::offset_of!(SystemProcessorPerformanceHitcount, percent_frequency),
            8
        );

        // Raw byte fixture (2 CPUs, 64-bit hits > u32::MAX, 0%/255% encoding).
        let big_hits: u64 = (u32::MAX as u64) + 123_456;
        let mut buf = Vec::new();
        buf.extend_from_slice(&2u32.to_le_bytes()); // ProcessorCount = 2
        buf.extend_from_slice(&12u32.to_le_bytes()); // Offset[0] = 12
        buf.extend_from_slice(&(12u32 + 8 + 32).to_le_bytes()); // Offset[1] = 52
        // CPU 0 header (8 bytes) + 2 hitcounts (32 bytes)
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&2u32.to_le_bytes());
        buf.extend_from_slice(&big_hits.to_le_bytes());
        buf.push(0u8);
        buf.extend_from_slice(&[0u8; 7]);
        buf.extend_from_slice(&(big_hits + 50).to_le_bytes());
        buf.push(255u8);
        buf.extend_from_slice(&[0u8; 7]);
        // CPU 1 header (8 bytes) + 1 hitcount (16 bytes)
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&(big_hits * 2).to_le_bytes());
        buf.push(140u8);
        buf.extend_from_slice(&[0u8; 7]);

        let parsed = parse_ppm_distribution(&buf).expect("valid raw PPM buffer");
        assert_eq!(
            parsed,
            vec![
                (0, vec![(big_hits, 0), (big_hits + 50, 255)]),
                (1, vec![(big_hits * 2, 140)]),
            ]
        );
        assert!(parse_ppm_distribution(&buf[..buf.len() - 1]).is_none());
    }

    #[test]
    fn issue38_frozen_power_current_does_not_mask_changing_pdh_frequency() {
        use std::sync::atomic::{AtomicU32, Ordering};
        static PDH_FREQ_VAL: AtomicU32 = AtomicU32::new(2400);

        unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
            0
        }
        unsafe extern "system" fn read_val(
            counter: *mut c_void,
            _: u32,
            _: *mut u32,
            value: *mut PdhFmtCounterValue,
        ) -> u32 {
            // SAFETY: test passes valid tag pointer and writable PdhFmtCounterValue.
            unsafe {
                (*value).status = 0;
                (*value).double_value = match *(counter.cast::<u8>()) {
                    1 => 22.0,
                    2 => f64::from(PDH_FREQ_VAL.load(Ordering::Relaxed)),
                    _ => unreachable!(),
                };
            }
            0
        }

        let mut tags = [1u8, 2u8];
        let mut cpu = test_cpu_collector();
        cpu.time_counter = (&raw mut tags[0]).cast();
        cpu.freq_counter = (&raw mut tags[1]).cast();
        cpu.collect_fn = Some(collect);
        cpu.get_val_fn = Some(read_val);
        // Simulate frozen CurrentMhz = 1900 (Issue #38)
        cpu.power_snapshot_override = Some(CpuPowerSnapshot {
            topology: None,
            references: None,
            reported_current_mhz: Some(1900),
        });

        PDH_FREQ_VAL.store(2400, Ordering::Relaxed);
        let s1 = cpu.sample(1900, Some(22.0));
        assert_eq!(s1.live_mhz, 2400);
        assert!(!s1.cpu_mhz_is_live);

        PDH_FREQ_VAL.store(3600, Ordering::Relaxed);
        let s2 = cpu.sample(1900, Some(22.0));
        assert_eq!(s2.live_mhz, 3600);
        assert!(!s2.cpu_mhz_is_live);

        // When PDH Frequency is absent, falls back to PowerCurrentReported (1900, is_live = false).
        cpu.freq_counter = std::ptr::null_mut();
        let s3 = cpu.sample(1900, Some(22.0));
        assert_eq!(s3.live_mhz, 1900);
        assert!(!s3.cpu_mhz_is_live);
    }

    #[test]
    fn issue38_resolution_priority_and_is_live_semantics() {
        let r1 = resolve_cpu_frequency(
            Some(4200),
            Some(4100),
            Some(4000),
            Some(1900),
            Some(3200),
            1900,
        );
        assert_eq!(r1.source, CpuFrequencySource::PdhPerProcessorPerformance);
        assert!(r1.is_live);

        let r2 = resolve_cpu_frequency(None, Some(4100), Some(4000), Some(1900), Some(3200), 1900);
        assert_eq!(r2.source, CpuFrequencySource::PdhTotalPerformance);
        assert!(r2.is_live);

        let r3 = resolve_cpu_frequency(None, None, Some(4000), Some(1900), Some(3200), 1900);
        assert_eq!(r3.source, CpuFrequencySource::PpmDistribution);
        assert!(r3.is_live);

        let r4 = resolve_cpu_frequency(None, None, None, Some(1900), Some(3200), 1900);
        assert_eq!(r4.source, CpuFrequencySource::PdhFrequencyReported);
        assert_eq!(r4.mhz, 3200);
        assert!(!r4.is_live);

        let r5 = resolve_cpu_frequency(None, None, None, Some(1900), None, 1800);
        assert_eq!(r5.source, CpuFrequencySource::PowerCurrentReported);
        assert_eq!(r5.mhz, 1900);
        assert!(!r5.is_live);

        let r6 = resolve_cpu_frequency(None, None, None, None, None, 1800);
        assert_eq!(r6.source, CpuFrequencySource::StaticReference);
        assert_eq!(r6.mhz, 1800);
        assert!(!r6.is_live);

        let r7 = resolve_cpu_frequency(None, None, None, None, None, 0);
        assert_eq!(r7.source, CpuFrequencySource::Unavailable);
        assert_eq!(r7.mhz, 0);
        assert!(!r7.is_live);
    }

    #[test]
    fn issue38_missing_per_processor_counter_retries_on_hybrid_without_repriming() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static ADD_CALLS: AtomicUsize = AtomicUsize::new(0);
        ADD_CALLS.store(0, Ordering::Relaxed);

        unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
            0
        }
        unsafe extern "system" fn read_val(
            counter: *mut c_void,
            _: u32,
            _: *mut u32,
            value: *mut PdhFmtCounterValue,
        ) -> u32 {
            // SAFETY: test passes valid tag pointer and writable PdhFmtCounterValue.
            unsafe {
                (*value).status = 0;
                (*value).double_value = match *(counter.cast::<u8>()) {
                    1 => 15.0,
                    2 => 100.0,
                    _ => unreachable!(),
                };
            }
            0
        }
        unsafe extern "system" fn dummy_arr(
            _: *mut c_void,
            _: u32,
            _: *mut u32,
            _: *mut u32,
            _: *mut PdhFmtCounterValueItemW,
        ) -> u32 {
            1
        }
        unsafe extern "system" fn add_record(
            _: *mut c_void,
            _: PCWSTR,
            _: usize,
            _: *mut *mut c_void,
        ) -> u32 {
            ADD_CALLS.fetch_add(1, Ordering::Relaxed);
            1
        }

        let hybrid_refs = CpuFrequencyReferences::from_entries([
            (
                CpuId {
                    group: 0,
                    processor: 0,
                },
                3200,
            ),
            (
                CpuId {
                    group: 0,
                    processor: 1,
                },
                2100,
            ),
        ])
        .unwrap();
        let mut tags = [1u8, 2u8];
        let mut cpu = test_cpu_collector();
        cpu.time_counter = (&raw mut tags[0]).cast();
        cpu.perf_total_counter = (&raw mut tags[1]).cast();
        cpu.perf_counter = std::ptr::null_mut(); // missing preferred counter
        cpu.add_fn = Some(add_record);
        cpu.collect_fn = Some(collect);
        cpu.get_val_fn = Some(read_val);
        cpu.get_array_fn = Some(dummy_arr);
        cpu.last_init_attempt = Some(Instant::now() - PDH_REINIT_BACKOFF - Duration::from_secs(1));
        cpu.power_snapshot_override = Some(snapshot_from_refs(Some(hybrid_refs), Some(1900)));

        let _ = cpu.sample(1900, Some(15.0));
        assert!(cpu.primed, "retrying missing counter must not reset primed");
        assert!(
            ADD_CALLS.load(Ordering::Relaxed) >= 1,
            "missing per-processor counter must be retried even when perf_total_counter exists"
        );
    }

    #[test]
    fn issue38_persistent_single_counter_api_error_removes_and_reattaches() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static REMOVE_CALLS: AtomicUsize = AtomicUsize::new(0);
        static ADD_CALLS: AtomicUsize = AtomicUsize::new(0);
        REMOVE_CALLS.store(0, Ordering::Relaxed);
        ADD_CALLS.store(0, Ordering::Relaxed);

        unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
            0
        }
        unsafe extern "system" fn read_val(
            counter: *mut c_void,
            _: u32,
            _: *mut u32,
            value: *mut PdhFmtCounterValue,
        ) -> u32 {
            // SAFETY: test passes valid tag pointer and writable PdhFmtCounterValue.
            unsafe {
                (*value).status = 0;
                (*value).double_value = match *(counter.cast::<u8>()) {
                    1 => 18.0,
                    _ => unreachable!(),
                };
            }
            0
        }
        unsafe extern "system" fn failing_arr(
            _: *mut c_void,
            _: u32,
            _: *mut u32,
            _: *mut u32,
            _: *mut PdhFmtCounterValueItemW,
        ) -> u32 {
            1
        }
        unsafe extern "system" fn remove_record(_: *mut c_void) -> u32 {
            REMOVE_CALLS.fetch_add(1, Ordering::Relaxed);
            0
        }
        unsafe extern "system" fn add_record(
            _: *mut c_void,
            _: PCWSTR,
            _: usize,
            _: *mut *mut c_void,
        ) -> u32 {
            ADD_CALLS.fetch_add(1, Ordering::Relaxed);
            1
        }

        let refs = CpuFrequencyReferences::from_entries([(
            CpuId {
                group: 0,
                processor: 0,
            },
            3000,
        )])
        .unwrap();
        let mut tags = [1u8, 2u8];
        let mut cpu = test_cpu_collector();
        cpu.time_counter = (&raw mut tags[0]).cast();
        cpu.perf_counter = (&raw mut tags[1]).cast();
        cpu.add_fn = Some(add_record);
        cpu.remove_fn = Some(remove_record);
        cpu.collect_fn = Some(collect);
        cpu.get_val_fn = Some(read_val);
        cpu.get_array_fn = Some(failing_arr);
        cpu.power_snapshot_override = Some(snapshot_from_refs(Some(refs), Some(1900)));

        // 3 consecutive API errors reach PDH_RECOVERY_THRESHOLD.
        for _ in 0..PDH_RECOVERY_THRESHOLD {
            let _ = cpu.sample(1900, Some(18.0));
        }
        assert_eq!(cpu.perf_array_fail_streak, PDH_RECOVERY_THRESHOLD);
        assert_eq!(REMOVE_CALLS.load(Ordering::Relaxed), 0);

        // Once backoff elapses, only the broken counter is removed and retried.
        cpu.last_init_attempt = Some(Instant::now() - PDH_REINIT_BACKOFF - Duration::from_secs(1));
        let _ = cpu.sample(1900, Some(18.0));
        assert_eq!(REMOVE_CALLS.load(Ordering::Relaxed), 1);
        assert!(ADD_CALLS.load(Ordering::Relaxed) >= 1);
        assert!(cpu.primed, "healthy query must remain primed");
        assert!(
            !cpu.time_counter.is_null(),
            "healthy time counter must stay attached"
        );
    }

    #[test]
    fn issue38_same_topology_power_query_failure_reuses_cached_references_and_sparse_masks() {
        // Sparse active processor mask: processors 1 and 3 active (mask 0b1010).
        let sparse_topo = ActiveCpuTopology::from_masks(vec![0b1010]).unwrap();
        assert_eq!(sparse_topo.active_count(), 2);
        assert!(sparse_topo.contains(CpuId {
            group: 0,
            processor: 1
        }));
        assert!(sparse_topo.contains(CpuId {
            group: 0,
            processor: 3
        }));
        assert!(!sparse_topo.contains(CpuId {
            group: 0,
            processor: 0
        }));

        let power_entries = vec![(
            0u16,
            vec![
                ProcessorPowerInfo {
                    number: 1,
                    max_mhz: 3000,
                    ..Default::default()
                },
                ProcessorPowerInfo {
                    number: 3,
                    max_mhz: 3000,
                    ..Default::default()
                },
            ],
        )];
        let sparse_refs = build_references_for_topology(&sparse_topo, &power_entries)
            .expect("sparse active processor numbers must be accepted");
        assert_eq!(sparse_refs.common_mhz, Some(3000));

        // Same topology + transient references == None reuses cached references without re-priming.
        unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
            0
        }
        unsafe extern "system" fn read_val(
            counter: *mut c_void,
            _: u32,
            _: *mut u32,
            value: *mut PdhFmtCounterValue,
        ) -> u32 {
            // SAFETY: test passes valid tag pointer and writable PdhFmtCounterValue.
            unsafe {
                (*value).status = 0;
                (*value).double_value = match *(counter.cast::<u8>()) {
                    1 => 20.0,
                    2 => 120.0,
                    _ => unreachable!(),
                };
            }
            0
        }

        let mut tags = [1u8, 2u8];
        let mut cpu = test_cpu_collector();
        cpu.time_counter = (&raw mut tags[0]).cast();
        cpu.perf_total_counter = (&raw mut tags[1]).cast();
        cpu.collect_fn = Some(collect);
        cpu.get_val_fn = Some(read_val);
        cpu.power_snapshot_override = Some(CpuPowerSnapshot {
            topology: Some(sparse_topo.clone()),
            references: Some(sparse_refs),
            reported_current_mhz: Some(1900),
        });
        let s1 = cpu.sample(1900, Some(20.0));
        assert_eq!(s1.live_mhz, 3600);
        assert!(s1.cpu_mhz_is_live);

        // Transient Power API failure on same topology -> still 3600 MHz live, primed stays true.
        cpu.power_snapshot_override = Some(CpuPowerSnapshot {
            topology: Some(sparse_topo),
            references: None,
            reported_current_mhz: Some(1900),
        });
        let s2 = cpu.sample(1900, Some(20.0));
        assert!(cpu.primed);
        assert_eq!(s2.live_mhz, 3600);
        assert!(s2.cpu_mhz_is_live);

        // Unconfirmed topology (None) must NOT blindly reuse stale references.
        cpu.power_snapshot_override = Some(CpuPowerSnapshot {
            topology: None,
            references: None,
            reported_current_mhz: Some(1900),
        });
        let s3 = cpu.sample(1900, Some(20.0));
        assert_eq!(s3.live_mhz, 1900);
        assert!(!s3.cpu_mhz_is_live);
    }

    #[test]
    fn issue38_single_group_zero_total_fallback_and_multigroup_guard() {
        unsafe extern "system" fn accept_zero_total_only(
            _: *mut c_void,
            path: PCWSTR,
            _: usize,
            counter: *mut *mut c_void,
        ) -> u32 {
            // SAFETY: path is a static NUL-terminated UTF-16 counter path.
            let s = unsafe { path.to_string().unwrap_or_default() };
            if s.contains("(0,_Total)") {
                unsafe {
                    *counter = std::ptr::dangling_mut::<c_void>();
                }
                0
            } else {
                1
            }
        }

        let q = std::ptr::dangling_mut::<c_void>();
        let (single, used_zero) = CpuCollector::add_total_counter_with_fallback(
            accept_zero_total_only,
            q,
            w!("\\Processor Information(_Total)\\% Processor Performance"),
            w!("\\Processor Information(0,_Total)\\% Processor Performance"),
            true,
            false,
        );
        assert!(!single.is_null(), "single-group must fall back to 0,_Total");
        assert!(used_zero);

        let (multi, multi_zero) = CpuCollector::add_total_counter_with_fallback(
            accept_zero_total_only,
            q,
            w!("\\Processor Information(_Total)\\% Processor Performance"),
            w!("\\Processor Information(0,_Total)\\% Processor Performance"),
            false,
            false,
        );
        assert!(
            multi.is_null(),
            "multi-group must NOT fall back to 0,_Total"
        );
        assert!(!multi_zero);

        // Runtime fallback: prefer_zero_total=true on single-group chooses 0,_Total even if _Total would add.
        unsafe extern "system" fn accept_all(
            _: *mut c_void,
            _: PCWSTR,
            _: usize,
            counter: *mut *mut c_void,
        ) -> u32 {
            unsafe {
                *counter = std::ptr::dangling_mut::<c_void>();
            }
            0
        }
        let (preferred, pref_zero) = CpuCollector::add_total_counter_with_fallback(
            accept_all,
            q,
            w!("\\Processor Information(_Total)\\% Processor Performance"),
            w!("\\Processor Information(0,_Total)\\% Processor Performance"),
            true,
            true,
        );
        assert!(!preferred.is_null());
        assert!(pref_zero);
    }

    #[test]
    fn issue38_remove_counter_failure_never_clears_handle_and_multigroup_invalidates_zero_total() {
        let mut tag = 1u8;
        let mut slot: *mut c_void = (&raw mut tag).cast();
        // Missing remove_fn -> must NOT clear slot.
        assert!(!CpuCollector::remove_counter_handle(None, &mut slot));
        assert!(!slot.is_null());

        unsafe extern "system" fn remove_fail(_: *mut c_void) -> u32 {
            1
        }
        assert!(!CpuCollector::remove_counter_handle(
            Some(remove_fail),
            &mut slot
        ));
        assert!(!slot.is_null());

        unsafe extern "system" fn remove_ok(_: *mut c_void) -> u32 {
            0
        }
        assert!(CpuCollector::remove_counter_handle(
            Some(remove_ok),
            &mut slot
        ));
        assert!(slot.is_null());

        // Transitioning to multi-group immediately invalidates 0,_Total-scoped counter handles.
        let mut tags = [1u8, 2u8];
        let mut cpu = test_cpu_collector();
        cpu.single_group_override = None;
        cpu.time_counter = (&raw mut tags[0]).cast();
        cpu.freq_counter = (&raw mut tags[1]).cast();
        cpu.freq_use_zero_total = true;
        cpu.remove_fn = Some(remove_ok);
        cpu.last_topology = ActiveCpuTopology::from_masks(vec![0b11]);
        cpu.power_snapshot_override = Some(CpuPowerSnapshot {
            topology: ActiveCpuTopology::from_masks(vec![0b11, 0b11]),
            references: None,
            reported_current_mhz: Some(2500),
        });
        let _ = cpu.sample(2500, Some(10.0));
        assert!(
            !cpu.freq_use_zero_total,
            "multi-group transition must clear single-group 0,_Total flag"
        );
        assert!(
            cpu.freq_counter.is_null(),
            "0,_Total counter handle must be removed on multi-group transition"
        );
    }
}
