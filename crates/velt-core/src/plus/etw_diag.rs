//! On-demand kernel ETW diagnostics (`DPC`, `ISR`, `CSWITCH`, `HARD_FAULTS`,
//! `PROCESS`, `FILE_IO`, `REGISTRY`, `NETWORK`, `PROFILE`) with server-side
//! windowed aggregation and an automatic inactivity/disconnect watchdog.
//!
//! Never runs at idle: sessions start only when explicitly requested and
//! automatically tear down if no heartbeat/snapshot arrives within
//! `watchdog_timeout_ms` (default 30s, clamped 5s..300s).

use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, ERROR_NOT_ENOUGH_MEMORY, ERROR_OPERATION_ABORTED,
    ERROR_SUCCESS, GetLastError, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::Security::SE_SYSTEM_PROFILE_NAME;
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_HEADER_FLAG_32_BIT_HEADER, EVENT_RECORD,
    EVENT_TRACE_CONTROL_QUERY, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_FLAG_CSWITCH,
    EVENT_TRACE_FLAG_DPC, EVENT_TRACE_FLAG_FILE_IO, EVENT_TRACE_FLAG_FILE_IO_INIT,
    EVENT_TRACE_FLAG_INTERRUPT, EVENT_TRACE_FLAG_MEMORY_HARD_FAULTS,
    EVENT_TRACE_FLAG_NETWORK_TCPIP, EVENT_TRACE_FLAG_PROCESS, EVENT_TRACE_FLAG_PROFILE,
    EVENT_TRACE_FLAG_REGISTRY, EVENT_TRACE_FLAG_THREAD, EVENT_TRACE_LOGFILEW,
    EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, EVENT_TRACE_SYSTEM_LOGGER_MODE, OpenTraceW,
    PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_RAW_TIMESTAMP,
    PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE, ProcessTrace, QueryAllTracesW, StartTraceW,
    WNODE_FLAG_TRACED_GUID,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::core::{GUID, PCWSTR, PWSTR};

use crate::CoreError;
use crate::plus::kernel_audit::enumerate_kernel_drivers;
use crate::plus::process_power::acquire_privilege;

// Kernel ETW provider GUIDs (NT Kernel Logger / SystemTraceProvider).
const PERFINFO_GUID: GUID = GUID::from_u128(0xce1dbfb4_137e_4da6_87b0_3f59aa102cbc);
const THREAD_GUID: GUID = GUID::from_u128(0x3d6fa8d1_fe05_11d0_9dda_00c04fd7ba7c);
const PAGEFAULT_GUID: GUID = GUID::from_u128(0x3d6fa8d3_fe05_11d0_9dda_00c04fd7ba7c);
const PROCESS_GUID: GUID = GUID::from_u128(0x3d6fa8d0_fe05_11d0_9dda_00c04fd7ba7c);
const FILE_IO_GUID: GUID = GUID::from_u128(0x90cbdc39_4a3e_11d1_84f4_0000f80464e3);
const REGISTRY_GUID: GUID = GUID::from_u128(0xae53722e_c863_11d2_8659_00c04fa321a1);
const TCPIP_GUID: GUID = GUID::from_u128(0x9a280ac0_c8e0_11d1_84e2_00c04fb998a2);
const UDPIP_GUID: GUID = GUID::from_u128(0xbf3a50c5_a9c9_4988_a005_2df0b7c80f80);

const INVALID_PROCESSTRACE_HANDLE: u64 = u64::MAX;

/// Bitmask flags selecting which kernel ETW event streams to enable.
pub mod flags {
    pub const DPC: u32 = 1 << 0;
    pub const INTERRUPT: u32 = 1 << 1;
    pub const CSWITCH: u32 = 1 << 2;
    pub const HARD_FAULTS: u32 = 1 << 3;
    pub const PROCESS: u32 = 1 << 4;
    pub const FILE_IO: u32 = 1 << 5;
    pub const REGISTRY: u32 = 1 << 6;
    pub const NETWORK: u32 = 1 << 7;
    pub const PROFILE: u32 = 1 << 8;

    pub const ALL_MASK: u32 =
        DPC | INTERRUPT | CSWITCH | HARD_FAULTS | PROCESS | FILE_IO | REGISTRY | NETWORK | PROFILE;
}

pub const DEFAULT_WATCHDOG_TIMEOUT_MS: u32 = 30_000;
const MIN_WATCHDOG_TIMEOUT_MS: u32 = 5_000;
const MAX_WATCHDOG_TIMEOUT_MS: u32 = 300_000;

const MAX_DPC_ISR_ENTRIES: usize = 32;
const MAX_PROCESS_ACTIVITY_ENTRIES: usize = 64;
const MAX_PROCESS_LIFECYCLE_RING: usize = 128;
const MAX_TRACKED_ROUTINES: usize = 4_096;
const MAX_TRACKED_PIDS: usize = 4_096;
const MAX_TRACKED_THREADS: usize = 32_768;
/// Sanity cap for a single DPC/ISR event duration (10 seconds in microseconds).
const MAX_SINGLE_LATENCY_US: u64 = 10_000_000;

/// Per-routine / per-driver DPC and ISR latency aggregate for a snapshot window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverLatencyEntry {
    pub driver_name: String,
    pub routine_address: u64,
    pub dpc_count: u64,
    pub dpc_total_us: u64,
    pub dpc_max_us: u64,
    pub isr_count: u64,
    pub isr_total_us: u64,
    pub isr_max_us: u64,
}

impl DriverLatencyEntry {
    pub fn total_us(&self) -> u64 {
        self.dpc_total_us.saturating_add(self.isr_total_us)
    }
}

/// Per-PID kernel activity aggregate for a snapshot window.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProcessEtwActivity {
    pub pid: u32,
    pub context_switches: u64,
    pub hard_faults: u64,
    pub file_ops: u64,
    pub registry_ops: u64,
    pub net_bytes: u64,
    pub profile_samples: u64,
}

impl ProcessEtwActivity {
    fn score(&self) -> u64 {
        self.context_switches
            .saturating_add(self.hard_faults.saturating_mul(16))
            .saturating_add(self.file_ops.saturating_mul(4))
            .saturating_add(self.registry_ops.saturating_mul(2))
            .saturating_add(self.profile_samples.saturating_mul(32))
            .saturating_add(self.net_bytes / 1024)
    }
}

/// Real-time process start/stop event captured by the kernel ETW process provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessLifecycleEvent {
    pub timestamp_100ns: i64,
    pub pid: u32,
    pub parent_pid: u32,
    pub is_start: bool,
    pub image_name: String,
}

/// Server-side windowed ETW kernel diagnostics snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EtwDiagSnapshot {
    pub active: bool,
    pub active_flags: u32,
    pub window_ms: u64,
    pub total_events: u64,
    pub events_lost: u32,
    pub dpc_isr_top: Vec<DriverLatencyEntry>,
    pub process_activity_top: Vec<ProcessEtwActivity>,
    pub recent_process_events: Vec<ProcessLifecycleEvent>,
}

impl EtwDiagSnapshot {
    pub fn inactive() -> Self {
        Self {
            active: false,
            active_flags: 0,
            window_ms: 0,
            total_events: 0,
            events_lost: 0,
            dpc_isr_top: Vec::new(),
            process_activity_top: Vec::new(),
            recent_process_events: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
struct DriverRange {
    base: u64,
    end: u64,
    name: String,
}

fn load_driver_ranges() -> Vec<DriverRange> {
    let Ok(drivers) = enumerate_kernel_drivers(false) else {
        return Vec::new();
    };
    let mut ranges: Vec<DriverRange> = drivers
        .into_iter()
        .filter(|d| d.image_base != 0 && d.image_size > 0)
        .map(|d| DriverRange {
            base: d.image_base,
            end: d.image_base.saturating_add(d.image_size as u64),
            name: d.name,
        })
        .collect();
    ranges.sort_unstable_by_key(|r| r.base);
    ranges
}

fn resolve_driver_name(ranges: &[DriverRange], addr: u64) -> String {
    if addr == 0 || ranges.is_empty() {
        return "<unknown>".to_owned();
    }
    let idx = ranges.partition_point(|r| r.base <= addr);
    if idx > 0 {
        let cand = &ranges[idx - 1];
        if addr >= cand.base && addr < cand.end {
            return cand.name.clone();
        }
    }
    format!("0x{addr:016X}")
}

#[derive(Default)]
struct RoutineAccum {
    dpc_count: u64,
    dpc_total_us: u64,
    dpc_max_us: u64,
    isr_count: u64,
    isr_total_us: u64,
    isr_max_us: u64,
}

#[derive(Default)]
struct DiagWindow {
    total_events: u64,
    routines: HashMap<u64, RoutineAccum>,
    by_pid: HashMap<u32, ProcessEtwActivity>,
    threads_to_pid: HashMap<u32, u32>,
    lifecycle: VecDeque<ProcessLifecycleEvent>,
}

struct EtwDiagAggregator {
    active: AtomicBool,
    flags: u32,
    driver_ranges: Vec<DriverRange>,
    window: Mutex<DiagWindow>,
    window_start: Mutex<Instant>,
    session_start: Instant,
    session_start_qpc: i64,
    qpc_freq: u64,
    last_heartbeat_ms: AtomicU64,
}

impl EtwDiagAggregator {
    fn new(
        flags: u32,
        driver_ranges: Vec<DriverRange>,
        qpc_freq: u64,
        session_start_qpc: i64,
    ) -> Self {
        let now = Instant::now();
        Self {
            active: AtomicBool::new(true),
            flags,
            driver_ranges,
            window: Mutex::new(DiagWindow::default()),
            window_start: Mutex::new(now),
            session_start: now,
            session_start_qpc,
            qpc_freq,
            last_heartbeat_ms: AtomicU64::new(0),
        }
    }

    fn touch_heartbeat(&self) {
        let elapsed = self.session_start.elapsed().as_millis() as u64;
        self.last_heartbeat_ms.store(elapsed, Ordering::Release);
    }

    fn ms_since_heartbeat(&self) -> u64 {
        let now_ms = self.session_start.elapsed().as_millis() as u64;
        let last = self.last_heartbeat_ms.load(Ordering::Acquire);
        now_ms.saturating_sub(last)
    }

    fn record_event(&self, ev: ParsedEtwEvent) {
        let Ok(mut w) = self.window.lock() else {
            return;
        };
        w.total_events = w.total_events.saturating_add(1);
        match ev {
            ParsedEtwEvent::Dpc {
                routine,
                duration_us,
            } => {
                if w.routines.len() < MAX_TRACKED_ROUTINES || w.routines.contains_key(&routine) {
                    let e = w.routines.entry(routine).or_default();
                    e.dpc_count = e.dpc_count.saturating_add(1);
                    e.dpc_total_us = e.dpc_total_us.saturating_add(duration_us);
                    if duration_us > e.dpc_max_us {
                        e.dpc_max_us = duration_us;
                    }
                }
            }
            ParsedEtwEvent::Isr {
                routine,
                duration_us,
            } => {
                if w.routines.len() < MAX_TRACKED_ROUTINES || w.routines.contains_key(&routine) {
                    let e = w.routines.entry(routine).or_default();
                    e.isr_count = e.isr_count.saturating_add(1);
                    e.isr_total_us = e.isr_total_us.saturating_add(duration_us);
                    if duration_us > e.isr_max_us {
                        e.isr_max_us = duration_us;
                    }
                }
            }
            ParsedEtwEvent::ThreadMap { tid, pid } => {
                if tid != 0
                    && is_valid_pid(pid)
                    && (w.threads_to_pid.len() < MAX_TRACKED_THREADS
                        || w.threads_to_pid.contains_key(&tid))
                {
                    w.threads_to_pid.insert(tid, pid);
                }
            }
            ParsedEtwEvent::ThreadUnmap { tid, pid } => {
                if tid != 0 && (pid == 0 || w.threads_to_pid.get(&tid).copied() == Some(pid)) {
                    w.threads_to_pid.remove(&tid);
                }
            }
            ParsedEtwEvent::ContextSwitch {
                new_tid,
                header_pid,
            } => {
                let pid = w
                    .threads_to_pid
                    .get(&new_tid)
                    .copied()
                    .filter(|&p| is_valid_pid(p))
                    .unwrap_or(header_pid);
                if is_valid_pid(pid)
                    && (w.by_pid.len() < MAX_TRACKED_PIDS || w.by_pid.contains_key(&pid))
                {
                    let e = w.by_pid.entry(pid).or_insert_with(|| ProcessEtwActivity {
                        pid,
                        ..Default::default()
                    });
                    e.context_switches = e.context_switches.saturating_add(1);
                }
            }
            ParsedEtwEvent::HardFault { pid } => {
                if is_valid_pid(pid)
                    && (w.by_pid.len() < MAX_TRACKED_PIDS || w.by_pid.contains_key(&pid))
                {
                    let e = w.by_pid.entry(pid).or_insert_with(|| ProcessEtwActivity {
                        pid,
                        ..Default::default()
                    });
                    e.hard_faults = e.hard_faults.saturating_add(1);
                }
            }
            ParsedEtwEvent::FileOp { pid } => {
                if is_valid_pid(pid)
                    && (w.by_pid.len() < MAX_TRACKED_PIDS || w.by_pid.contains_key(&pid))
                {
                    let e = w.by_pid.entry(pid).or_insert_with(|| ProcessEtwActivity {
                        pid,
                        ..Default::default()
                    });
                    e.file_ops = e.file_ops.saturating_add(1);
                }
            }
            ParsedEtwEvent::RegistryOp { pid } => {
                if is_valid_pid(pid)
                    && (w.by_pid.len() < MAX_TRACKED_PIDS || w.by_pid.contains_key(&pid))
                {
                    let e = w.by_pid.entry(pid).or_insert_with(|| ProcessEtwActivity {
                        pid,
                        ..Default::default()
                    });
                    e.registry_ops = e.registry_ops.saturating_add(1);
                }
            }
            ParsedEtwEvent::NetBytes { pid, bytes } => {
                if is_valid_pid(pid)
                    && (w.by_pid.len() < MAX_TRACKED_PIDS || w.by_pid.contains_key(&pid))
                {
                    let e = w.by_pid.entry(pid).or_insert_with(|| ProcessEtwActivity {
                        pid,
                        ..Default::default()
                    });
                    e.net_bytes = e.net_bytes.saturating_add(bytes);
                }
            }
            ParsedEtwEvent::ProfileSample { tid, header_pid } => {
                let pid = w
                    .threads_to_pid
                    .get(&tid)
                    .copied()
                    .filter(|&p| is_valid_pid(p))
                    .unwrap_or(header_pid);
                if is_valid_pid(pid)
                    && (w.by_pid.len() < MAX_TRACKED_PIDS || w.by_pid.contains_key(&pid))
                {
                    let e = w.by_pid.entry(pid).or_insert_with(|| ProcessEtwActivity {
                        pid,
                        ..Default::default()
                    });
                    e.profile_samples = e.profile_samples.saturating_add(1);
                }
            }
            ParsedEtwEvent::ProcessLifecycle(ev) => {
                if w.lifecycle.len() >= MAX_PROCESS_LIFECYCLE_RING {
                    w.lifecycle.pop_front();
                }
                w.lifecycle.push_back(ev);
            }
        }
    }

    fn take_snapshot(&self, events_lost: u32) -> EtwDiagSnapshot {
        self.touch_heartbeat();
        let now = Instant::now();
        let window_ms = match self.window_start.lock() {
            Ok(mut guard) => {
                let ms = now.saturating_duration_since(*guard).as_millis() as u64;
                *guard = now;
                ms
            }
            Err(_) => 0,
        };

        let (total_events, routines, by_pid, lifecycle) = match self.window.lock() {
            Ok(mut w) => {
                let total = w.total_events;
                w.total_events = 0;
                let routines = std::mem::take(&mut w.routines);
                let by_pid = std::mem::take(&mut w.by_pid);
                let lifecycle = std::mem::take(&mut w.lifecycle);
                (total, routines, by_pid, lifecycle)
            }
            Err(_) => return EtwDiagSnapshot::inactive(),
        };

        let mut dpc_isr_top: Vec<DriverLatencyEntry> = routines
            .into_iter()
            .map(|(routine_address, acc)| DriverLatencyEntry {
                driver_name: resolve_driver_name(&self.driver_ranges, routine_address),
                routine_address,
                dpc_count: acc.dpc_count,
                dpc_total_us: acc.dpc_total_us,
                dpc_max_us: acc.dpc_max_us,
                isr_count: acc.isr_count,
                isr_total_us: acc.isr_total_us,
                isr_max_us: acc.isr_max_us,
            })
            .collect();
        // Keep the largest observed DPC and ISR even if a frequently invoked
        // routine has greater total time. Retain over-limit routines next.
        if dpc_isr_top.len() > MAX_DPC_ISR_ENTRIES {
            let peak_dpc = dpc_isr_top
                .iter()
                .max_by_key(|e| (e.dpc_max_us, e.total_us()))
                .filter(|e| e.dpc_count > 0)
                .map(|e| e.routine_address);
            let peak_isr = dpc_isr_top
                .iter()
                .max_by_key(|e| (e.isr_max_us, e.total_us()))
                .filter(|e| e.isr_count > 0)
                .map(|e| e.routine_address);
            dpc_isr_top.sort_unstable_by_key(|e| {
                let peak = e.dpc_max_us.max(e.isr_max_us);
                let addr = Some(e.routine_address);
                std::cmp::Reverse((addr == peak_dpc || addr == peak_isr, peak, e.total_us()))
            });
        }
        dpc_isr_top.truncate(MAX_DPC_ISR_ENTRIES);
        dpc_isr_top.sort_unstable_by_key(|e| std::cmp::Reverse(e.total_us()));

        let mut process_activity_top: Vec<ProcessEtwActivity> = by_pid.into_values().collect();
        process_activity_top.sort_unstable_by_key(|p| std::cmp::Reverse(p.score()));
        process_activity_top.truncate(MAX_PROCESS_ACTIVITY_ENTRIES);

        EtwDiagSnapshot {
            active: self.active.load(Ordering::Acquire),
            active_flags: self.flags,
            window_ms,
            total_events,
            events_lost,
            dpc_isr_top,
            process_activity_top,
            recent_process_events: lifecycle.into_iter().collect(),
        }
    }
}

// --- Pure, bounds-checked ETW payload parsers ---

#[derive(Debug, PartialEq, Eq)]
enum ParsedEtwEvent {
    Dpc { routine: u64, duration_us: u64 },
    Isr { routine: u64, duration_us: u64 },
    ThreadMap { tid: u32, pid: u32 },
    ThreadUnmap { tid: u32, pid: u32 },
    ContextSwitch { new_tid: u32, header_pid: u32 },
    HardFault { pid: u32 },
    FileOp { pid: u32 },
    RegistryOp { pid: u32 },
    NetBytes { pid: u32, bytes: u64 },
    ProfileSample { tid: u32, header_pid: u32 },
    ProcessLifecycle(ProcessLifecycleEvent),
}

fn read_u32_le(data: &[u8], off: usize) -> Option<u32> {
    let s = data.get(off..off + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_i64_le(data: &[u8], off: usize) -> Option<i64> {
    let s = data.get(off..off + 8)?;
    Some(i64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

fn read_ptr_le(data: &[u8], off: usize, is_32bit: bool) -> Option<u64> {
    if is_32bit {
        read_u32_le(data, off).map(u64::from)
    } else {
        let s = data.get(off..off + 8)?;
        Some(u64::from_le_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    }
}

/// Converts a raw QPC tick delta into microseconds, clamped to `MAX_SINGLE_LATENCY_US`.
fn compute_duration_us(event_ts: i64, initial_ts: i64, qpc_freq: u64) -> Option<u64> {
    if qpc_freq == 0 {
        return None;
    }
    let delta_ticks = event_ts.checked_sub(initial_ts)?;
    if delta_ticks <= 0 {
        return None;
    }
    let us = (u128::from(delta_ticks as u64) * 1_000_000) / u128::from(qpc_freq);
    Some(us.min(u128::from(MAX_SINGLE_LATENCY_US)) as u64)
}

/// Converts a raw QPC timestamp into 100 ns units relative to the session start, matching the
/// lifecycle table's millisecond column (`timestamp_100ns / 10_000`).
fn relative_timestamp_100ns(timestamp_qpc: i64, session_start_qpc: i64, qpc_freq: u64) -> i64 {
    if qpc_freq == 0 || session_start_qpc <= 0 {
        return 0;
    }
    let delta_ticks = timestamp_qpc.saturating_sub(session_start_qpc).max(0) as u128;
    (delta_ticks * 10_000_000 / u128::from(qpc_freq)).min(i64::MAX as u128) as i64
}

fn parse_process_lifecycle(
    data: &[u8],
    is_32bit: bool,
    version: u8,
    timestamp_100ns: i64,
    is_start: bool,
) -> Option<ProcessLifecycleEvent> {
    let ptr_size = if is_32bit { 4 } else { 8 };
    // Process_TypeGroup1 (v2/v3/v4):
    //   UniqueProcessKey (ptr), ProcessId (u32), ParentId (u32), SessionId (u32), ExitStatus (i32)
    //   v3+: DirectoryTableBase (ptr)
    //   v4+: Flags (u32)
    //   followed by variable-length UserSID (4-byte 0 if absent, or TOKEN_USER header + SID)
    //   followed by NUL-terminated ANSI ImageFileName.
    let pid = read_u32_le(data, ptr_size)?;
    let parent_pid = read_u32_le(data, ptr_size + 4)?;

    let mut off = ptr_size + 16; // past UniqueProcessKey + PID + ParentId + SessionId + ExitStatus
    if version >= 3 {
        off = off.checked_add(ptr_size)?; // DirectoryTableBase
    }
    if version >= 4 {
        off = off.checked_add(4)?; // Flags
    }

    // Parse ETW MOF SID encoding:
    // If first 4 bytes == 0 -> null SID (4 bytes); otherwise skip TOKEN_USER prefix (ptr_size * 2)
    // followed by binary SID (1 revision + 1 subauth_count + 6 authority + 4 * subauth_count).
    let mut image_name = String::new();
    if let Some(sid_marker) = read_u32_le(data, off) {
        let sid_end = if sid_marker == 0 {
            off.checked_add(4)
        } else {
            let sid_start = off.checked_add(ptr_size * 2);
            sid_start.and_then(|s| {
                let sub_auth_count = *data.get(s + 1)? as usize;
                let sid_len = 8usize.checked_add(sub_auth_count.checked_mul(4)?)?;
                s.checked_add(sid_len)
            })
        };
        if let Some(name_start) = sid_end
            && name_start < data.len()
        {
            let rest = &data[name_start..];
            let nul = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
            let raw_name = &rest[..nul.min(260)];
            image_name = String::from_utf8_lossy(raw_name).into_owned();
        }
    }

    Some(ProcessLifecycleEvent {
        timestamp_100ns,
        pid,
        parent_pid,
        is_start,
        image_name,
    })
}

#[allow(clippy::too_many_arguments)]
fn parse_etw_record(
    provider: GUID,
    opcode: u8,
    version: u8,
    header_pid: u32,
    timestamp_qpc: i64,
    qpc_freq: u64,
    is_32bit: bool,
    data: &[u8],
) -> Option<ParsedEtwEvent> {
    if provider == PERFINFO_GUID {
        return match opcode {
            // 66 = ThreadedDPC, 68 = DPC, 69 = TimerDPC
            66 | 68 | 69 => {
                let initial_time = read_i64_le(data, 0)?;
                let routine = read_ptr_le(data, 8, is_32bit)?;
                let duration_us = compute_duration_us(timestamp_qpc, initial_time, qpc_freq)?;
                Some(ParsedEtwEvent::Dpc {
                    routine,
                    duration_us,
                })
            }
            // 67 = ISR
            67 => {
                let initial_time = read_i64_le(data, 0)?;
                let routine = read_ptr_le(data, 8, is_32bit)?;
                let duration_us = compute_duration_us(timestamp_qpc, initial_time, qpc_freq)?;
                Some(ParsedEtwEvent::Isr {
                    routine,
                    duration_us,
                })
            }
            // 46 = SampledProfile (InstructionPointer: ptr, ThreadId: u32, Count: u16)
            46 => {
                let ptr_size = if is_32bit { 4 } else { 8 };
                let tid = read_u32_le(data, ptr_size)?;
                Some(ParsedEtwEvent::ProfileSample { tid, header_pid })
            }
            _ => None,
        };
    }

    if provider == THREAD_GUID {
        let (pid_offset, tid_offset) = if version == 0 { (4, 0) } else { (0, 4) };
        return match opcode {
            // 1 = Start, 3 = DCStart
            1 | 3 => {
                let pid = read_u32_le(data, pid_offset)?;
                let tid = read_u32_le(data, tid_offset)?;
                Some(ParsedEtwEvent::ThreadMap { tid, pid })
            }
            // 2 = End, 4 = DCStop
            2 | 4 => {
                let pid = read_u32_le(data, pid_offset)?;
                let tid = read_u32_le(data, tid_offset)?;
                Some(ParsedEtwEvent::ThreadUnmap { tid, pid })
            }
            // 36 = CSwitch: NewThreadId (u32 at 0), OldThreadId (u32 at 4)
            36 => {
                let new_tid = read_u32_le(data, 0)?;
                Some(ParsedEtwEvent::ContextSwitch {
                    new_tid,
                    header_pid,
                })
            }
            _ => None,
        };
    }

    // PageFault_HardFault (opcode 32) and legacy HardPageFault type 14 (`MM_HPF`).
    if provider == PAGEFAULT_GUID && matches!(opcode, 14 | 32) {
        return Some(ParsedEtwEvent::HardFault { pid: header_pid });
    }

    if provider == PROCESS_GUID && matches!(opcode, 1..=4) {
        let is_start = matches!(opcode, 1 | 3);
        return parse_process_lifecycle(data, is_32bit, version, timestamp_qpc, is_start)
            .map(ParsedEtwEvent::ProcessLifecycle);
    }

    if provider == FILE_IO_GUID {
        return Some(ParsedEtwEvent::FileOp { pid: header_pid });
    }

    if provider == REGISTRY_GUID {
        return Some(ParsedEtwEvent::RegistryOp { pid: header_pid });
    }

    // TcpIp: Send/Recv IPv4 (10, 11) and IPv6 (26, 27).
    // UdpIp: Send/Recv IPv4 (10, 11, 42, 43) and IPv6 (26, 27, 44, 45).
    // Both TypeGroup1/2 layouts carry PID at offset 0 (u32) and transfer size at offset 4 (u32).
    let is_net_transfer = (provider == TCPIP_GUID && matches!(opcode, 10 | 11 | 26 | 27))
        || (provider == UDPIP_GUID && matches!(opcode, 10 | 11 | 26 | 27 | 42..=45));
    if is_net_transfer {
        let pid = read_u32_le(data, 0)
            .filter(|&p| p != 0)
            .unwrap_or(header_pid);
        let bytes = u64::from(read_u32_le(data, 4).unwrap_or(0));
        return Some(ParsedEtwEvent::NetBytes { pid, bytes });
    }

    None
}

unsafe extern "system" fn diag_event_callback(record: *mut EVENT_RECORD) {
    if record.is_null() {
        return;
    }
    // SAFETY: ETW passes a valid EVENT_RECORD pointer with our Arc context pointer.
    let rec = unsafe { &*record };
    let ctx = rec.UserContext;
    if ctx.is_null() {
        return;
    }
    // SAFETY: Context points to the live EtwDiagAggregator owned by EtwDiagSession until ProcessTrace exits.
    let agg = unsafe { &*(ctx.cast::<EtwDiagAggregator>()) };
    if !agg.active.load(Ordering::Relaxed) {
        return;
    }

    let is_32bit = (rec.EventHeader.Flags & EVENT_HEADER_FLAG_32_BIT_HEADER as u16) != 0;
    let data = if rec.UserData.is_null() || rec.UserDataLength == 0 {
        &[][..]
    } else {
        // SAFETY: ETW guarantees UserData points to UserDataLength readable bytes.
        unsafe {
            std::slice::from_raw_parts(rec.UserData.cast::<u8>(), rec.UserDataLength as usize)
        }
    };

    let header_pid = if rec.EventHeader.ProcessId == u32::MAX {
        0
    } else {
        rec.EventHeader.ProcessId
    };
    if let Some(mut parsed) = parse_etw_record(
        rec.EventHeader.ProviderId,
        rec.EventHeader.EventDescriptor.Opcode,
        rec.EventHeader.EventDescriptor.Version,
        header_pid,
        rec.EventHeader.TimeStamp,
        agg.qpc_freq,
        is_32bit,
        data,
    ) {
        if let ParsedEtwEvent::ProcessLifecycle(ref mut ev) = parsed {
            ev.timestamp_100ns = relative_timestamp_100ns(
                rec.EventHeader.TimeStamp,
                agg.session_start_qpc,
                agg.qpc_freq,
            );
        }
        agg.record_event(parsed);
    }
}

#[inline]
fn is_valid_pid(pid: u32) -> bool {
    pid != 0 && pid != u32::MAX
}

fn translate_kernel_flags(diag_flags: u32) -> u32 {
    let mut k = 0u32;
    if (diag_flags & flags::DPC) != 0 {
        k |= EVENT_TRACE_FLAG_DPC.0;
    }
    if (diag_flags & flags::INTERRUPT) != 0 {
        k |= EVENT_TRACE_FLAG_INTERRUPT.0;
    }
    if (diag_flags & flags::CSWITCH) != 0 {
        k |= EVENT_TRACE_FLAG_CSWITCH.0 | EVENT_TRACE_FLAG_THREAD.0;
    }
    if (diag_flags & flags::HARD_FAULTS) != 0 {
        k |= EVENT_TRACE_FLAG_MEMORY_HARD_FAULTS.0;
    }
    if (diag_flags & flags::PROCESS) != 0 {
        k |= EVENT_TRACE_FLAG_PROCESS.0;
    }
    if (diag_flags & flags::FILE_IO) != 0 {
        k |= EVENT_TRACE_FLAG_FILE_IO_INIT.0 | EVENT_TRACE_FLAG_FILE_IO.0;
    }
    if (diag_flags & flags::REGISTRY) != 0 {
        k |= EVENT_TRACE_FLAG_REGISTRY.0;
    }
    if (diag_flags & flags::NETWORK) != 0 {
        k |= EVENT_TRACE_FLAG_NETWORK_TCPIP.0;
    }
    if (diag_flags & flags::PROFILE) != 0 {
        k |= EVENT_TRACE_FLAG_PROFILE.0 | EVENT_TRACE_FLAG_THREAD.0;
    }
    k
}

fn diag_session_identity() -> (Vec<u16>, GUID) {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let name = format!("VeltPlusDiag-{pid}-{seq}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // Unique non-zero per-session GUID for EVENT_TRACE_SYSTEM_LOGGER_MODE.
    let raw =
        0x7c8a_91e2_4b3d_4e5f_a000_0000_0000_0000u128 ^ ((u128::from(pid) << 64) | u128::from(seq));
    let guid = GUID::from_u128(if raw == 0 { 1 } else { raw });
    (name, guid)
}

/// Builds an 8-byte aligned `EVENT_TRACE_PROPERTIES` buffer with trailing session name populated.
fn query_qpc_frequency() -> Result<u64, CoreError> {
    let mut freq = 0i64;
    // SAFETY: `freq` is a valid writable stack slot.
    unsafe { QueryPerformanceFrequency(&mut freq) }
        .map_err(|err| CoreError::Win32(err.code().0 as u32 & 0xffff))?;
    u64::try_from(freq)
        .ok()
        .filter(|&f| f > 0)
        .ok_or(CoreError::Win32(ERROR_INVALID_PARAMETER.0))
}

fn query_qpc_counter() -> Option<i64> {
    let mut counter = 0i64;
    // SAFETY: `counter` is a valid writable stack slot.
    if unsafe { QueryPerformanceCounter(&mut counter) }.is_ok() && counter > 0 {
        Some(counter)
    } else {
        None
    }
}

fn build_diag_trace_properties(
    name_utf16: &[u16],
    session_guid: GUID,
    enable_flags: u32,
) -> Vec<u64> {
    let props_size = size_of::<EVENT_TRACE_PROPERTIES>();
    let name_bytes = std::mem::size_of_val(name_utf16);
    let total_bytes = props_size + name_bytes + 64;
    let total_u64s = total_bytes.div_ceil(size_of::<u64>());
    let mut buf = vec![0u64; total_u64s];

    let mut props = EVENT_TRACE_PROPERTIES::default();
    props.Wnode.BufferSize = (total_u64s * size_of::<u64>()) as u32;
    props.Wnode.Guid = session_guid;
    props.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    // ClientContext = 1 (QPC): the event header and DPC/ISR InitialTime payload both carry
    // raw QPC ticks; the consumer requests PROCESS_TRACE_MODE_RAW_TIMESTAMP so ETW does not
    // rewrite the header clock and durations remain sub-microsecond accurate.
    props.Wnode.ClientContext = 1;
    props.BufferSize = 64; // 64 KiB per buffer (recommended for real-time kernel tracing)
    props.MinimumBuffers = 4;
    props.MaximumBuffers = 32;
    props.FlushTimer = 1; // Flush real-time buffers every 1s for responsive UI updates
    props.LogFileMode = EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_SYSTEM_LOGGER_MODE;
    props.EnableFlags = windows::Win32::System::Diagnostics::Etw::EVENT_TRACE_FLAG(enable_flags);
    props.LoggerNameOffset = props_size as u32;

    // SAFETY: `buf` is 8-byte aligned and sized >= props_size + name_bytes.
    unsafe {
        let base = buf.as_mut_ptr().cast::<u8>();
        std::ptr::copy_nonoverlapping((&raw const props).cast::<u8>(), base, props_size);
        std::ptr::copy_nonoverlapping(
            name_utf16.as_ptr().cast::<u8>(),
            base.add(props_size),
            name_bytes,
        );
    }
    buf
}

/// Extracts the owner PID from Velt-owned ETW session names:
/// - `VeltPlusDiag-<pid>-<seq>`
/// - `VeltKernelTelemetry-<ver>-<pid>-<seq>`
fn parse_velt_session_owner_pid(name: &str) -> Option<u32> {
    if let Some(rest) = name.strip_prefix("VeltPlusDiag-") {
        return rest.split('-').next()?.parse::<u32>().ok();
    }
    if let Some(rest) = name.strip_prefix("VeltKernelTelemetry-") {
        let mut parts = rest.split('-');
        let _ver = parts.next()?;
        return parts.next()?.parse::<u32>().ok();
    }
    None
}

fn is_process_definitely_dead(pid: u32) -> bool {
    if pid <= 4 || pid == std::process::id() {
        return false;
    }
    // SAFETY: OpenProcess with SYNCHRONIZE lets WaitForSingleObject(..., 0) test whether the
    // process object is signaled (terminated), avoiding GetExitCodeProcess's STILL_ACTIVE (259) ambiguity.
    match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
        Ok(raw) => {
            // SAFETY: raw is a newly opened owned process handle.
            let owned = unsafe { OwnedHandle::from_raw_handle(raw.0) };
            // SAFETY: owned holds a valid process handle with SYNCHRONIZE access.
            unsafe { WaitForSingleObject(HANDLE(owned.as_raw_handle()), 0) == WAIT_OBJECT_0 }
        }
        Err(err) => {
            let code = err.code().0 as u32 & 0xFFFF;
            // ERROR_INVALID_PARAMETER means no process exists with this PID.
            // ERROR_ACCESS_DENIED means the process IS alive (higher privilege) — never stop it.
            code == ERROR_INVALID_PARAMETER.0
        }
    }
}

/// Stops any orphaned `VeltPlusDiag-*` or `VeltKernelTelemetry-*` ETW sessions whose owner
/// process has already exited, reclaiming Windows's limited 8-slot System Logger table so
/// `StartTraceW` does not fail with `ERROR_NO_SYSTEM_RESOURCES` (1450).
fn reap_orphaned_velt_etw_sessions() {
    const MAX_SESSIONS: usize = 64;
    const NAME_CHARS: usize = 256;
    let props_size = size_of::<EVENT_TRACE_PROPERTIES>();
    let per_slot_bytes = props_size + NAME_CHARS * 2 * 2;
    let per_slot_u64s = per_slot_bytes.div_ceil(size_of::<u64>());
    let mut backing: Vec<Vec<u64>> = (0..MAX_SESSIONS)
        .map(|_| {
            let mut slot = vec![0u64; per_slot_u64s];
            let mut props = EVENT_TRACE_PROPERTIES::default();
            props.Wnode.BufferSize = (per_slot_u64s * size_of::<u64>()) as u32;
            props.LoggerNameOffset = props_size as u32;
            props.LogFileNameOffset = (props_size + NAME_CHARS * 2) as u32;
            // SAFETY: slot is 8-byte aligned and sized >= props_size.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    (&raw const props).cast::<u8>(),
                    slot.as_mut_ptr().cast::<u8>(),
                    props_size,
                );
            }
            slot
        })
        .collect();
    let mut ptrs: Vec<*mut EVENT_TRACE_PROPERTIES> = backing
        .iter_mut()
        .map(|s| s.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>())
        .collect();
    let mut session_count = 0u32;
    // SAFETY: `ptrs` contains MAX_SESSIONS valid 8-byte aligned EVENT_TRACE_PROPERTIES buffers.
    let err = unsafe { QueryAllTracesW(&mut ptrs, &mut session_count) };
    if err != ERROR_SUCCESS {
        return;
    }

    let count = (session_count as usize).min(MAX_SESSIONS);
    for slot in &backing[..count] {
        let base = slot.as_ptr().cast::<u8>();
        let total_bytes = slot.len() * size_of::<u64>();
        // SAFETY: slot holds a valid EVENT_TRACE_PROPERTIES written by QueryAllTracesW.
        let props = unsafe { &*(base.cast::<EVENT_TRACE_PROPERTIES>()) };
        let name_off = props.LoggerNameOffset as usize;
        if name_off == 0 || name_off >= total_bytes {
            continue;
        }
        let max_units = (total_bytes - name_off) / 2;
        let mut units = Vec::new();
        for i in 0..max_units {
            // SAFETY: name_off + i * 2 + 2 <= total_bytes.
            let ch = unsafe { std::ptr::read_unaligned(base.add(name_off + i * 2).cast::<u16>()) };
            if ch == 0 {
                break;
            }
            units.push(ch);
        }
        let session_name = String::from_utf16_lossy(&units);
        let Some(owner_pid) = parse_velt_session_owner_pid(&session_name) else {
            continue;
        };
        if !is_process_definitely_dead(owner_pid) {
            continue;
        }
        units.push(0);
        let mut stop_buf = build_diag_trace_properties(&units, props.Wnode.Guid, 0);
        // SAFETY: Stopping an orphaned Velt-owned ETW session whose owner PID has exited.
        let _ = unsafe {
            ControlTraceW(
                CONTROLTRACE_HANDLE::default(),
                PCWSTR(units.as_ptr()),
                stop_buf.as_mut_ptr().cast(),
                EVENT_TRACE_CONTROL_STOP,
            )
        };
    }
}

struct EtwDiagSession {
    name: Vec<u16>,
    session_guid: GUID,
    trace_handle: CONTROLTRACE_HANDLE,
    open_handle: PROCESSTRACE_HANDLE,
    aggregator: Arc<EtwDiagAggregator>,
    consumer_thread: Option<JoinHandle<()>>,
    watchdog_timeout_ms: u64,
}

// SAFETY: ETW handles are synchronized by Windows and owned solely by EtwDiagSession.
unsafe impl Send for EtwDiagSession {}

impl EtwDiagSession {
    fn start(diag_flags: u32, watchdog_timeout_ms: u32) -> Result<Self, CoreError> {
        let masked_flags = diag_flags & flags::ALL_MASK;
        if masked_flags == 0 {
            return Err(CoreError::Win32(ERROR_INVALID_PARAMETER.0));
        }

        // Kernel system loggers (EVENT_TRACE_SYSTEM_LOGGER_MODE) require SeSystemProfilePrivilege.
        let _prof_guard =
            acquire_privilege(SE_SYSTEM_PROFILE_NAME).ok_or(CoreError::AccessDenied)?;

        // Reclaim any orphaned Velt ETW sessions from crashed/killed prior runs before claiming
        // one of Windows's limited 8 System Logger slots.
        reap_orphaned_velt_etw_sessions();

        let enable_flags = translate_kernel_flags(masked_flags);
        let (mut name, session_guid) = diag_session_identity();
        let mut start_buf = build_diag_trace_properties(&name, session_guid, enable_flags);
        let mut trace_handle = CONTROLTRACE_HANDLE::default();
        let qpc_freq = query_qpc_frequency()?;
        let session_start_qpc = query_qpc_counter().unwrap_or(0);

        // SAFETY: start_buf is 8-byte aligned EVENT_TRACE_PROPERTIES; name is NUL-terminated.
        let start_err = unsafe {
            StartTraceW(
                &mut trace_handle,
                PCWSTR(name.as_ptr()),
                start_buf.as_mut_ptr().cast(),
            )
        };
        if start_err != ERROR_SUCCESS {
            return Err(if start_err == ERROR_ACCESS_DENIED {
                CoreError::AccessDenied
            } else {
                CoreError::Win32(start_err.0)
            });
        }

        let driver_ranges = if (masked_flags & (flags::DPC | flags::INTERRUPT)) != 0 {
            load_driver_ranges()
        } else {
            Vec::new()
        };
        let aggregator = Arc::new(EtwDiagAggregator::new(
            masked_flags,
            driver_ranges,
            qpc_freq,
            session_start_qpc,
        ));

        let mut logfile = EVENT_TRACE_LOGFILEW {
            LoggerName: PWSTR(name.as_mut_ptr()),
            Context: Arc::as_ptr(&aggregator).cast::<c_void>().cast_mut(),
            ..Default::default()
        };
        logfile.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME
            | PROCESS_TRACE_MODE_EVENT_RECORD
            | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
        logfile.Anonymous2.EventRecordCallback = Some(diag_event_callback);

        // SAFETY: name and aggregator remain alive until consumer_thread is joined in Drop.
        let open_handle = unsafe { OpenTraceW(&mut logfile) };
        if open_handle.Value == INVALID_PROCESSTRACE_HANDLE {
            // Capture OpenTraceW's failure code before cleanup APIs can clobber LastError.
            // SAFETY: `GetLastError` takes no pointers and reads only the thread error state.
            let open_err = unsafe { GetLastError().0 };
            let mut stop_buf = build_diag_trace_properties(&name, session_guid, 0);
            // SAFETY: Stopping the newly started owned trace handle on OpenTraceW failure.
            let _ = unsafe {
                ControlTraceW(
                    trace_handle,
                    PCWSTR::null(),
                    stop_buf.as_mut_ptr().cast(),
                    EVENT_TRACE_CONTROL_STOP,
                )
            };
            return Err(CoreError::Win32(open_err));
        }

        let agg_bg = Arc::clone(&aggregator);
        let consumer_thread = match thread::Builder::new()
            .name("velt-plus-etw-diag".to_owned())
            .spawn(move || {
                let handles = [open_handle];
                // SAFETY: open_handle is valid and agg_bg keeps EtwDiagAggregator alive.
                let _ = unsafe { ProcessTrace(&handles, None, None) };
                agg_bg.active.store(false, Ordering::Release);
            }) {
            Ok(h) => h,
            Err(_) => {
                // SAFETY: Cleaning up both owned handles on thread spawn failure.
                unsafe {
                    let _ = CloseTrace(open_handle);
                    let mut stop_buf = build_diag_trace_properties(&name, session_guid, 0);
                    let _ = ControlTraceW(
                        trace_handle,
                        PCWSTR::null(),
                        stop_buf.as_mut_ptr().cast(),
                        EVENT_TRACE_CONTROL_STOP,
                    );
                }
                return Err(CoreError::Win32(ERROR_NOT_ENOUGH_MEMORY.0));
            }
        };

        let clamped_timeout =
            watchdog_timeout_ms.clamp(MIN_WATCHDOG_TIMEOUT_MS, MAX_WATCHDOG_TIMEOUT_MS) as u64;

        Ok(Self {
            name,
            session_guid,
            trace_handle,
            open_handle,
            aggregator,
            consumer_thread: Some(consumer_thread),
            watchdog_timeout_ms: clamped_timeout,
        })
    }

    fn query_events_lost(&self) -> u32 {
        let mut buf = build_diag_trace_properties(&self.name, self.session_guid, 0);
        // SAFETY: trace_handle is our owned session handle; buf is 8-byte aligned.
        let err = unsafe {
            ControlTraceW(
                self.trace_handle,
                PCWSTR::null(),
                buf.as_mut_ptr().cast(),
                EVENT_TRACE_CONTROL_QUERY,
            )
        };
        if err != ERROR_SUCCESS {
            return 0;
        }
        // SAFETY: buf holds a valid EVENT_TRACE_PROPERTIES populated by ControlTraceW.
        let props = unsafe { &*(buf.as_ptr().cast::<EVENT_TRACE_PROPERTIES>()) };
        props
            .EventsLost
            .saturating_add(props.RealTimeBuffersLost)
            .saturating_add(props.LogBuffersLost)
    }

    fn snapshot(&self) -> EtwDiagSnapshot {
        let lost = self.query_events_lost();
        self.aggregator.take_snapshot(lost)
    }
}

impl Drop for EtwDiagSession {
    fn drop(&mut self) {
        self.aggregator.active.store(false, Ordering::Release);
        let mut stop_buf = build_diag_trace_properties(&self.name, self.session_guid, 0);
        // SAFETY: Stopping our owned ETW session handle so ProcessTrace unblocks.
        let _ = unsafe {
            ControlTraceW(
                self.trace_handle,
                PCWSTR::null(),
                stop_buf.as_mut_ptr().cast(),
                EVENT_TRACE_CONTROL_STOP,
            )
        };
        // Join the consumer thread before CloseTrace so ProcessTrace never races with handle close.
        if let Some(h) = self.consumer_thread.take() {
            let _ = h.join();
        }
        if self.open_handle.Value != INVALID_PROCESSTRACE_HANDLE {
            // SAFETY: ProcessTrace has exited; closing our owned consumer handle once.
            let _ = unsafe { CloseTrace(self.open_handle) };
        }
    }
}

// --- Process-global ETW Diagnostics Manager with Inactivity Watchdog ---

struct ManagerState {
    session: Option<EtwDiagSession>,
    generation: u64,
}

struct EtwDiagManager {
    state: Mutex<ManagerState>,
    wake: Condvar,
}

static GLOBAL_ETW_MANAGER: OnceLock<Arc<EtwDiagManager>> = OnceLock::new();

fn global_manager() -> &'static Arc<EtwDiagManager> {
    GLOBAL_ETW_MANAGER.get_or_init(|| {
        Arc::new(EtwDiagManager {
            state: Mutex::new(ManagerState {
                session: None,
                generation: 0,
            }),
            wake: Condvar::new(),
        })
    })
}

/// Starts (or restarts) the on-demand kernel ETW diagnostics session with a disconnect
/// watchdog that automatically stops the session if no snapshots arrive within
/// `watchdog_timeout_ms` (clamped to 5s..300s).
pub fn start_etw_diag(diag_flags: u32, watchdog_timeout_ms: u32) -> Result<(), CoreError> {
    let mgr = global_manager();
    let expected_gen = {
        let guard = mgr
            .state
            .lock()
            .map_err(|_| CoreError::Win32(ERROR_INVALID_PARAMETER.0))?;
        guard.generation
    };

    let new_session = EtwDiagSession::start(diag_flags, watchdog_timeout_ms)?;
    let timeout_ms = new_session.watchdog_timeout_ms;

    let (old_session, my_gen) = {
        let mut guard = mgr
            .state
            .lock()
            .map_err(|_| CoreError::Win32(ERROR_INVALID_PARAMETER.0))?;
        if guard.generation != expected_gen {
            drop(guard);
            drop(new_session);
            return Err(CoreError::Win32(ERROR_OPERATION_ABORTED.0));
        }
        guard.generation = guard.generation.saturating_add(1);
        let generation = guard.generation;
        let old = guard.session.replace(new_session);
        mgr.wake.notify_all();
        (old, generation)
    };
    // Drop any previous session outside the mutex so ControlTraceW/join never blocks readers.
    drop(old_session);

    let mgr_bg = Arc::clone(mgr);
    if thread::Builder::new()
        .name("velt-plus-etw-watchdog".to_owned())
        .spawn(move || {
            let mut guard = match mgr_bg.state.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            loop {
                if guard.generation != my_gen {
                    return;
                }
                let expired = match guard.session.as_ref() {
                    Some(sess) => {
                        !sess.aggregator.active.load(Ordering::Acquire)
                            || sess.aggregator.ms_since_heartbeat() >= timeout_ms
                    }
                    None => return,
                };
                if expired {
                    let dropped = guard.session.take();
                    drop(guard);
                    drop(dropped);
                    return;
                }
                guard = match mgr_bg.wake.wait_timeout(guard, Duration::from_secs(1)) {
                    Ok((g, _)) => g,
                    Err(_) => return,
                };
            }
        })
        .is_err()
    {
        let aborted = match mgr.state.lock() {
            Ok(mut guard) if guard.generation == my_gen => {
                guard.generation = guard.generation.saturating_add(1);
                let s = guard.session.take();
                mgr.wake.notify_all();
                s
            }
            _ => None,
        };
        drop(aborted);
        return Err(CoreError::Win32(ERROR_NOT_ENOUGH_MEMORY.0));
    }

    Ok(())
}

/// Returns the current windowed ETW diagnostics snapshot and resets the window counters
/// (also refreshing the inactivity watchdog heartbeat).
pub fn snapshot_etw_diag() -> EtwDiagSnapshot {
    let mgr = global_manager();
    let Ok(guard) = mgr.state.lock() else {
        return EtwDiagSnapshot::inactive();
    };
    match guard.session.as_ref() {
        Some(sess) => sess.snapshot(),
        None => EtwDiagSnapshot::inactive(),
    }
}

/// Stops any active kernel ETW diagnostics session cleanly and joins its consumer thread.
pub fn stop_etw_diag() {
    let mgr = global_manager();
    let old = match mgr.state.lock() {
        Ok(mut guard) => {
            guard.generation = guard.generation.saturating_add(1);
            let s = guard.session.take();
            mgr.wake.notify_all();
            s
        }
        Err(_) => None,
    };
    drop(old);
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_QPC_FREQ: u64 = 10_000_000;

    #[test]
    fn dpc_and_isr_parsers_compute_exact_microseconds() {
        // 64-bit DPC payload: InitialTime (i64) + Routine (u64)
        let initial_ts = 1_000_000i64;
        let event_ts = 1_002_500i64; // 2500 * 100ns = 250 us
        let routine = 0xffff_f800_1234_5678u64;

        let mut payload = Vec::new();
        payload.extend_from_slice(&initial_ts.to_le_bytes());
        payload.extend_from_slice(&routine.to_le_bytes());

        let dpc = parse_etw_record(
            PERFINFO_GUID,
            68,
            2,
            0,
            event_ts,
            TEST_QPC_FREQ,
            false,
            &payload,
        )
        .unwrap();
        assert_eq!(
            dpc,
            ParsedEtwEvent::Dpc {
                routine,
                duration_us: 250,
            }
        );

        let isr = parse_etw_record(
            PERFINFO_GUID,
            67,
            2,
            0,
            event_ts,
            TEST_QPC_FREQ,
            false,
            &payload,
        )
        .unwrap();
        assert_eq!(
            isr,
            ParsedEtwEvent::Isr {
                routine,
                duration_us: 250,
            }
        );

        // A typical 3.6 GHz QPC frequency yields sub-microsecond accurate durations.
        assert_eq!(compute_duration_us(36_000, 0, 3_600_000_000), Some(10));
        assert_eq!(compute_duration_us(3_600, 0, 3_600_000_000), Some(1));
        assert_eq!(compute_duration_us(1, 0, 3_600_000_000), Some(0));
        assert_eq!(compute_duration_us(1_000, 0, 0), None);
        assert_eq!(compute_duration_us(i64::MAX, i64::MIN, TEST_QPC_FREQ), None);
        assert_eq!(compute_duration_us(100, 100, TEST_QPC_FREQ), None);
        assert_eq!(compute_duration_us(100, 200, TEST_QPC_FREQ), None);
        // Relative lifecycle timestamps convert QPC ticks to 100 ns units from session start.
        assert_eq!(
            relative_timestamp_100ns(3_600_000_000 * 2, 3_600_000_000, 3_600_000_000),
            10_000_000
        );
        assert_eq!(relative_timestamp_100ns(100, 500, 3_600_000_000), 0);
    }

    #[test]
    fn process_lifecycle_parser_extracts_pid_ppid_and_image_name() {
        // v4 x64 payload with null SID (4 zero bytes) followed by "notepad.exe\0"
        let mut payload = Vec::new();
        payload.extend_from_slice(&0xffff_e000_0000_0001u64.to_le_bytes()); // UniqueProcessKey
        payload.extend_from_slice(&4242u32.to_le_bytes()); // PID
        payload.extend_from_slice(&1000u32.to_le_bytes()); // ParentId
        payload.extend_from_slice(&1u32.to_le_bytes()); // SessionId
        payload.extend_from_slice(&0i32.to_le_bytes()); // ExitStatus
        payload.extend_from_slice(&0u64.to_le_bytes()); // DirectoryTableBase (v3+)
        payload.extend_from_slice(&0u32.to_le_bytes()); // Flags (v4+)
        payload.extend_from_slice(&0u32.to_le_bytes()); // Null SID
        payload.extend_from_slice(b"notepad.exe\0");

        for (opcode, expected_start) in [(1u8, true), (2u8, false), (3u8, true), (4u8, false)] {
            let parsed = parse_etw_record(
                PROCESS_GUID,
                opcode,
                4,
                1000,
                999_999,
                TEST_QPC_FREQ,
                false,
                &payload,
            )
            .unwrap();
            assert_eq!(
                parsed,
                ParsedEtwEvent::ProcessLifecycle(ProcessLifecycleEvent {
                    timestamp_100ns: 999_999,
                    pid: 4242,
                    parent_pid: 1000,
                    is_start: expected_start,
                    image_name: "notepad.exe".to_owned(),
                })
            );
        }
    }

    #[test]
    fn thread_parser_handles_v0_offsets_and_unmaps_ended_threads() {
        let mut v0 = Vec::new();
        v0.extend_from_slice(&777u32.to_le_bytes()); // ThreadId at 0 in v0
        v0.extend_from_slice(&500u32.to_le_bytes()); // ProcessId at 4 in v0
        assert_eq!(
            parse_etw_record(THREAD_GUID, 1, 0, 0, 1, TEST_QPC_FREQ, false, &v0),
            Some(ParsedEtwEvent::ThreadMap { tid: 777, pid: 500 })
        );
        assert_eq!(
            parse_etw_record(THREAD_GUID, 2, 0, 0, 2, TEST_QPC_FREQ, false, &v0),
            Some(ParsedEtwEvent::ThreadUnmap { tid: 777, pid: 500 })
        );

        let mut v2 = Vec::new();
        v2.extend_from_slice(&500u32.to_le_bytes()); // ProcessId at 0 in v2+
        v2.extend_from_slice(&777u32.to_le_bytes()); // ThreadId at 4 in v2+
        assert_eq!(
            parse_etw_record(THREAD_GUID, 3, 2, 0, 3, TEST_QPC_FREQ, false, &v2),
            Some(ParsedEtwEvent::ThreadMap { tid: 777, pid: 500 })
        );
        assert_eq!(
            parse_etw_record(THREAD_GUID, 4, 2, 0, 4, TEST_QPC_FREQ, false, &v2),
            Some(ParsedEtwEvent::ThreadUnmap { tid: 777, pid: 500 })
        );

        let agg = EtwDiagAggregator::new(flags::CSWITCH, Vec::new(), TEST_QPC_FREQ, 0);
        agg.record_event(ParsedEtwEvent::ThreadMap { tid: 777, pid: 500 });
        // Mismatched PID unmap must not clobber active mapping.
        agg.record_event(ParsedEtwEvent::ThreadUnmap { tid: 777, pid: 999 });
        agg.record_event(ParsedEtwEvent::ContextSwitch {
            new_tid: 777,
            header_pid: 0,
        });
        let snap1 = agg.take_snapshot(0);
        assert_eq!(snap1.process_activity_top.len(), 1);
        assert_eq!(snap1.process_activity_top[0].pid, 500);

        // Matching PID unmap removes stale thread entry.
        agg.record_event(ParsedEtwEvent::ThreadUnmap { tid: 777, pid: 500 });
        agg.record_event(ParsedEtwEvent::ContextSwitch {
            new_tid: 777,
            header_pid: 0,
        });
        let snap2 = agg.take_snapshot(0);
        assert!(snap2.process_activity_top.is_empty());
    }

    #[test]
    fn net_parser_handles_tcp_and_udp_ipv4_and_ipv6_opcodes() {
        let mut payload = Vec::new();
        payload.extend_from_slice(&8080u32.to_le_bytes()); // PID
        payload.extend_from_slice(&1400u32.to_le_bytes()); // transfer size

        for opcode in [10u8, 11, 26, 27] {
            assert_eq!(
                parse_etw_record(TCPIP_GUID, opcode, 2, 0, 1, TEST_QPC_FREQ, false, &payload),
                Some(ParsedEtwEvent::NetBytes {
                    pid: 8080,
                    bytes: 1400,
                })
            );
        }
        // UDP-only opcodes 42..=45 should not match TcpIp.
        assert_eq!(
            parse_etw_record(TCPIP_GUID, 44, 2, 0, 1, TEST_QPC_FREQ, false, &payload),
            None
        );

        for opcode in [10u8, 11, 26, 27, 42, 43, 44, 45] {
            assert_eq!(
                parse_etw_record(UDPIP_GUID, opcode, 2, 0, 1, TEST_QPC_FREQ, false, &payload),
                Some(ParsedEtwEvent::NetBytes {
                    pid: 8080,
                    bytes: 1400,
                })
            );
        }
    }

    #[test]
    fn aggregator_resolves_driver_ranges_and_ranks_top_latencies() {
        let ranges = vec![
            DriverRange {
                base: 0xffff_f800_0010_0000,
                end: 0xffff_f800_0020_0000,
                name: "nvlddmkm.sys".to_owned(),
            },
            DriverRange {
                base: 0xffff_f800_0030_0000,
                end: 0xffff_f800_0040_0000,
                name: "ndis.sys".to_owned(),
            },
        ];
        let agg = EtwDiagAggregator::new(
            flags::DPC | flags::INTERRUPT | flags::CSWITCH,
            ranges,
            TEST_QPC_FREQ,
            0,
        );

        agg.record_event(ParsedEtwEvent::Dpc {
            routine: 0xffff_f800_0010_1234,
            duration_us: 400,
        });
        agg.record_event(ParsedEtwEvent::Dpc {
            routine: 0xffff_f800_0010_1234,
            duration_us: 900,
        });
        agg.record_event(ParsedEtwEvent::Isr {
            routine: 0xffff_f800_0030_0080,
            duration_us: 150,
        });
        agg.record_event(ParsedEtwEvent::ThreadMap { tid: 77, pid: 500 });
        agg.record_event(ParsedEtwEvent::ContextSwitch {
            new_tid: 77,
            header_pid: 0,
        });

        let snap = agg.take_snapshot(2);
        assert!(snap.active);
        assert_eq!(snap.events_lost, 2);
        assert_eq!(snap.dpc_isr_top.len(), 2);
        assert_eq!(snap.dpc_isr_top[0].driver_name, "nvlddmkm.sys");
        assert_eq!(snap.dpc_isr_top[0].dpc_count, 2);
        assert_eq!(snap.dpc_isr_top[0].dpc_total_us, 1300);
        assert_eq!(snap.dpc_isr_top[0].dpc_max_us, 900);
        assert_eq!(snap.dpc_isr_top[1].driver_name, "ndis.sys");
        assert_eq!(snap.dpc_isr_top[1].isr_count, 1);
        assert_eq!(snap.process_activity_top.len(), 1);
        assert_eq!(snap.process_activity_top[0].pid, 500);
        assert_eq!(snap.process_activity_top[0].context_switches, 1);

        // Second snapshot must start with reset window counters.
        let snap2 = agg.take_snapshot(0);
        assert_eq!(snap2.total_events, 0);
        assert!(snap2.dpc_isr_top.is_empty());
    }

    #[test]
    fn inactive_snapshot_returned_when_stopped() {
        stop_etw_diag();
        let snap = snapshot_etw_diag();
        assert!(!snap.active);
        assert_eq!(snap.total_events, 0);
    }
}
