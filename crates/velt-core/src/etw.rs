//! User-mode real-time ETW session (`EVENT_TRACE_SYSTEM_LOGGER_MODE`) for per-process
//! physical disk I/O and TCP/UDP network byte telemetry.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_HEADER_FLAG_32_BIT_HEADER, EVENT_RECORD,
    EVENT_TRACE_CONTROL_QUERY, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_FLAG_DISK_IO,
    EVENT_TRACE_FLAG_DISK_IO_INIT, EVENT_TRACE_FLAG_NETWORK_TCPIP, EVENT_TRACE_FLAG_THREAD,
    EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE,
    EVENT_TRACE_SYSTEM_LOGGER_MODE, OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD,
    PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE, ProcessTrace, StartTraceW,
    WNODE_FLAG_TRACED_GUID,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::core::{GUID, PCWSTR, PWSTR};

fn session_name(session_id: u32) -> Vec<u16> {
    static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);
    let sequence = NEXT_SESSION.fetch_add(1, Ordering::Relaxed);
    format!(
        "VeltKernelTelemetry-{session_id}-{}-{sequence}",
        std::process::id()
    )
    .encode_utf16()
    .chain(Some(0))
    .collect()
}

const DISK_IO_GUID: GUID = GUID::from_u128(0x3d6fa8d4_fe05_11d0_9dda_00c04fd7ba7c);
const THREAD_GUID: GUID = GUID::from_u128(0x3d6fa8d1_fe05_11d0_9dda_00c04fd7ba7c);
const TCPIP_GUID: GUID = GUID::from_u128(0x9a280ac0_c8e0_11d1_84e2_00c04fb998a2);
const UDP_IP_GUID: GUID = GUID::from_u128(0xbf3a50c5_a9c9_4988_a005_2df0b7c80f80);

const INVALID_PROCESSTRACE_HANDLE: u64 = u64::MAX;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct EtwProcessBytes {
    pub disk_bytes: u64,
    pub net_bytes: u64,
}

#[derive(Default)]
pub(crate) struct EtwAccumulator {
    data: Mutex<EtwData>,
    active: AtomicBool,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct EtwLostCounters {
    pub events_lost: u32,
    pub log_buffers_lost: u32,
    pub real_time_buffers_lost: u32,
}

impl EtwLostCounters {
    fn any_lost(self) -> bool {
        self.events_lost > 0 || self.log_buffers_lost > 0 || self.real_time_buffers_lost > 0
    }

    fn increased_since(self, prev: Self) -> bool {
        self.events_lost > prev.events_lost
            || self.log_buffers_lost > prev.log_buffers_lost
            || self.real_time_buffers_lost > prev.real_time_buffers_lost
    }
}

#[derive(Default)]
struct EtwData {
    by_pid: HashMap<u32, EtwProcessBytes>,
    threads: HashMap<u32, u32>,
    pending_irps: HashMap<u64, u32>,
    disk_unattributed: bool,
    primed: bool,
    last_lost: Option<EtwLostCounters>,
}

pub(crate) struct EtwRates {
    pub by_pid: HashMap<u32, (u64, u64)>,
    pub disk_valid: bool,
    pub net_valid: bool,
}

impl EtwRates {
    pub fn disk_rate(&self, pid: u32, nt_rate: u64) -> u64 {
        if self.disk_valid {
            self.by_pid.get(&pid).map_or(0, |rates| rates.0)
        } else {
            nt_rate
        }
    }

    pub fn net_rate(&self, pid: u32, fallback_rate: u64) -> u64 {
        if self.net_valid {
            self.by_pid.get(&pid).map_or(0, |rates| rates.1)
        } else {
            fallback_rate
        }
    }
}

impl EtwAccumulator {
    #[cfg(test)]
    fn record_disk(&self, pid: u32, bytes: u64) {
        if bytes == 0 {
            return;
        }
        if let Ok(mut data) = self.data.lock() {
            let entry = data.by_pid.entry(pid).or_default();
            entry.disk_bytes = entry.disk_bytes.saturating_add(bytes);
        }
    }

    fn record(&self, event: EtwMetricEvent) {
        let Ok(mut data) = self.data.lock() else {
            return;
        };
        match event {
            EtwMetricEvent::Thread { tid, pid, ended } => {
                if ended {
                    if data.threads.get(&tid) == Some(&pid) {
                        data.threads.remove(&tid);
                    }
                } else if valid_pid(pid) {
                    data.threads.insert(tid, pid);
                }
            }
            EtwMetricEvent::DiskInit { irp, pid, tid } => {
                let pid = if valid_pid(pid) {
                    Some(pid)
                } else {
                    tid.and_then(|t| data.threads.get(&t).copied())
                };
                data.pending_irps.remove(&irp);
                if let Some(pid) = pid.filter(|_| irp != 0) {
                    // Bound outstanding requests if completion events are lost.
                    if data.pending_irps.len() >= 65_536 {
                        data.pending_irps.clear();
                    }
                    data.pending_irps.insert(irp, pid);
                }
            }
            EtwMetricEvent::DiskIo { tid, irp, bytes } => {
                let init_pid = data.pending_irps.remove(&irp);
                let pid = init_pid.or_else(|| tid.and_then(|t| data.threads.get(&t).copied()));
                if let Some(pid) = pid.filter(|p| valid_pid(*p)) {
                    let entry = data.by_pid.entry(pid).or_default();
                    entry.disk_bytes = entry.disk_bytes.saturating_add(bytes);
                } else if bytes > 0 {
                    data.disk_unattributed = true;
                }
            }
            EtwMetricEvent::NetIo { pid, bytes } => {
                let entry = data.by_pid.entry(pid).or_default();
                entry.net_bytes = entry.net_bytes.saturating_add(bytes);
            }
        }
    }

    #[cfg(test)]
    fn take_rates(&self, elapsed_secs: f64) -> EtwRates {
        self.take_rates_with_lost(elapsed_secs, None)
    }

    fn take_rates_with_lost(&self, elapsed_secs: f64, lost: Option<EtwLostCounters>) -> EtwRates {
        let Ok(mut data) = self.data.lock() else {
            return EtwRates {
                by_pid: HashMap::new(),
                disk_valid: false,
                net_valid: false,
            };
        };
        let drained = std::mem::take(&mut data.by_pid);
        let unattributed = std::mem::take(&mut data.disk_unattributed);
        let lost_increased = match lost {
            Some(curr) => {
                let increased = data
                    .last_lost
                    .map_or_else(|| curr.any_lost(), |prev| curr.increased_since(prev));
                data.last_lost = Some(curr);
                increased
            }
            None => false,
        };
        if lost_increased {
            data.pending_irps.clear();
            data.threads.clear();
        }
        let is_active = self.active.load(Ordering::Acquire);
        let was_primed = data.primed;
        data.primed = is_active;
        let valid_dt = elapsed_secs.is_finite() && elapsed_secs >= crate::MIN_RATE_DT_SECS;
        let base_valid = is_active && was_primed && !lost_increased && valid_dt;
        let disk_valid = base_valid && !unattributed;
        let net_valid = base_valid;
        EtwRates {
            by_pid: compute_rates_from_bytes(&drained, elapsed_secs),
            disk_valid,
            net_valid,
        }
    }
}

pub(crate) fn compute_rates_from_bytes(
    bytes_by_pid: &HashMap<u32, EtwProcessBytes>,
    elapsed_secs: f64,
) -> HashMap<u32, (u64, u64)> {
    if !elapsed_secs.is_finite() || elapsed_secs < crate::MIN_RATE_DT_SECS {
        return HashMap::new();
    }
    bytes_by_pid
        .iter()
        .map(|(&pid, b)| {
            (
                pid,
                (
                    (b.disk_bytes as f64 / elapsed_secs) as u64,
                    (b.net_bytes as f64 / elapsed_secs) as u64,
                ),
            )
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EtwMetricEvent {
    Thread {
        tid: u32,
        pid: u32,
        ended: bool,
    },
    DiskInit {
        irp: u64,
        pid: u32,
        tid: Option<u32>,
    },
    DiskIo {
        tid: Option<u32>,
        irp: u64,
        bytes: u64,
    },
    NetIo {
        pid: u32,
        bytes: u64,
    },
}

fn valid_pid(pid: u32) -> bool {
    pid != 0 && pid != u32::MAX
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn read_pointer(data: &[u8], offset: usize, is_32_bit: bool) -> Option<u64> {
    if is_32_bit {
        read_u32(data, offset).map(u64::from)
    } else {
        Some(u64::from_le_bytes(
            data.get(offset..offset + 8)?.try_into().ok()?,
        ))
    }
}

pub(crate) fn parse_event_payload(
    provider: &GUID,
    opcode: u8,
    version: u8,
    is_32_bit: bool,
    header_pid: u32,
    header_tid: u32,
    user_data: &[u8],
) -> Option<EtwMetricEvent> {
    if *provider == THREAD_GUID && matches!(opcode, 1..=4) {
        let (pid_offset, tid_offset) = if version == 0 { (4, 0) } else { (0, 4) };
        return Some(EtwMetricEvent::Thread {
            pid: read_u32(user_data, pid_offset)?,
            tid: read_u32(user_data, tid_offset)?,
            ended: matches!(opcode, 2 | 4),
        });
    }
    if *provider == DISK_IO_GUID {
        if matches!(opcode, 12 | 13) {
            let tid = if version >= 3 {
                read_u32(user_data, if is_32_bit { 4 } else { 8 })
            } else {
                Some(header_tid)
            };
            return Some(EtwMetricEvent::DiskInit {
                irp: read_pointer(user_data, 0, is_32_bit)?,
                pid: header_pid,
                tid,
            });
        }
        if !matches!(opcode, 10 | 11) || version > 3 {
            return None;
        }
        let pointer_size = if is_32_bit { 4 } else { 8 };
        // IssuingThreadId follows HighResResponseTime in the extended completion payload.
        let tid = if version >= 2 {
            read_u32(user_data, 32 + 2 * pointer_size)
        } else {
            None
        };
        return Some(EtwMetricEvent::DiskIo {
            tid,
            irp: read_pointer(user_data, 24 + pointer_size, is_32_bit)?,
            bytes: u64::from(read_u32(user_data, 8)?),
        });
    }

    if *provider == TCPIP_GUID || *provider == UDP_IP_GUID {
        // TcpIp / UdpIp Send/Recv IPv4 (10/11) and IPv6 (26/27): PID at 0, size at 4.
        if !matches!(opcode, 10 | 11 | 26 | 27) || user_data.len() < 8 {
            return None;
        }
        let pid = u32::from_le_bytes([user_data[0], user_data[1], user_data[2], user_data[3]]);
        if pid == u32::MAX {
            return None;
        }
        let size = u32::from_le_bytes([user_data[4], user_data[5], user_data[6], user_data[7]]);
        return Some(EtwMetricEvent::NetIo {
            pid,
            bytes: u64::from(size),
        });
    }

    None
}

unsafe extern "system" fn event_record_callback(record: *mut EVENT_RECORD) {
    if record.is_null() {
        return;
    }
    // SAFETY: ETW passes a valid EVENT_RECORD pointer for the duration of the callback.
    let rec = unsafe { &*record };
    if rec.UserContext.is_null() {
        return;
    }
    // SAFETY: UserContext was initialized from Arc::as_ptr(&accumulator) and lives until thread join.
    let acc = unsafe { &*(rec.UserContext.cast::<EtwAccumulator>()) };
    let data = if rec.UserData.is_null() || rec.UserDataLength == 0 {
        &[]
    } else {
        // SAFETY: ETW guarantees UserData points to UserDataLength readable bytes.
        unsafe {
            std::slice::from_raw_parts(rec.UserData.cast::<u8>(), rec.UserDataLength as usize)
        }
    };
    let header = &rec.EventHeader;
    if let Some(ev) = parse_event_payload(
        &header.ProviderId,
        header.EventDescriptor.Opcode,
        header.EventDescriptor.Version,
        header.Flags & EVENT_HEADER_FLAG_32_BIT_HEADER as u16 != 0,
        header.ProcessId,
        header.ThreadId,
        data,
    ) {
        acc.record(ev);
    }
}

fn build_trace_properties(name: &[u16]) -> Vec<u8> {
    let props_size = size_of::<EVENT_TRACE_PROPERTIES>();
    let total_size = props_size + std::mem::size_of_val(name);
    let mut buf = vec![0u8; total_size];
    let props = EVENT_TRACE_PROPERTIES {
        Wnode: windows::Win32::System::Diagnostics::Etw::WNODE_HEADER {
            BufferSize: total_size as u32,
            Flags: WNODE_FLAG_TRACED_GUID,
            ClientContext: 1,
            ..Default::default()
        },
        BufferSize: 64,
        MinimumBuffers: 4,
        MaximumBuffers: 16,
        LogFileMode: EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_SYSTEM_LOGGER_MODE,
        FlushTimer: 1,
        EnableFlags: EVENT_TRACE_FLAG_DISK_IO
            | EVENT_TRACE_FLAG_DISK_IO_INIT
            | EVENT_TRACE_FLAG_THREAD
            | EVENT_TRACE_FLAG_NETWORK_TCPIP,
        LoggerNameOffset: props_size as u32,
        ..Default::default()
    };
    // SAFETY: buf is at least size_of::<EVENT_TRACE_PROPERTIES>() bytes and properly sized.
    unsafe {
        std::ptr::copy_nonoverlapping(
            (&props as *const EVENT_TRACE_PROPERTIES).cast::<u8>(),
            buf.as_mut_ptr(),
            props_size,
        );
    }
    buf
}

pub(crate) struct EtwCollector {
    name: Vec<u16>,
    trace_handle: CONTROLTRACE_HANDLE,
    open_handle: PROCESSTRACE_HANDLE,
    accumulator: Arc<EtwAccumulator>,
    thread: Option<JoinHandle<()>>,
}

// SAFETY: Windows synchronizes trace handles; the callback's Arc context lives through consumer join.
unsafe impl Send for EtwCollector {}

impl EtwCollector {
    pub fn try_start() -> Option<Self> {
        let mut session_id = 0;
        // SAFETY: Current PID is valid; session_id is a writable DWORD.
        unsafe { ProcessIdToSessionId(std::process::id(), &mut session_id) }.ok()?;
        let mut name = session_name(session_id);
        let mut start_buf = build_trace_properties(&name);
        let mut trace_handle = CONTROLTRACE_HANDLE::default();
        // SAFETY: start_buf holds valid EVENT_TRACE_PROPERTIES; trace_handle is writable.
        let start_err = unsafe {
            StartTraceW(
                &mut trace_handle,
                PCWSTR(name.as_ptr()),
                start_buf.as_mut_ptr().cast(),
            )
        };
        if start_err != ERROR_SUCCESS {
            return None;
        }

        let accumulator = Arc::new(EtwAccumulator::default());
        accumulator.active.store(true, Ordering::Release);

        let logger_name = PWSTR(name.as_mut_ptr());
        let mut logfile = EVENT_TRACE_LOGFILEW {
            LoggerName: logger_name,
            Context: Arc::as_ptr(&accumulator).cast::<c_void>().cast_mut(),
            ..Default::default()
        };
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(event_record_callback);

        // SAFETY: name is NUL-terminated and retained by the collector; callback context is an owned Arc.
        let open_handle = unsafe { OpenTraceW(&mut logfile) };
        if open_handle.Value == INVALID_PROCESSTRACE_HANDLE {
            let mut cleanup_buf = build_trace_properties(&name);
            // SAFETY: StartTraceW returned this owned handle; a null name stops only that session.
            let _ = unsafe {
                ControlTraceW(
                    trace_handle,
                    PCWSTR::null(),
                    cleanup_buf.as_mut_ptr().cast(),
                    EVENT_TRACE_CONTROL_STOP,
                )
            };
            return None;
        }

        let acc_bg = Arc::clone(&accumulator);
        let thread = thread::Builder::new()
            .name("velt-etw".to_owned())
            .spawn(Box::new(move || {
                let handles = [open_handle];
                // SAFETY: open_handle is valid and accumulator remains alive until Drop joins this thread.
                let _ = unsafe { ProcessTrace(&handles, None, None) };
                acc_bg.active.store(false, Ordering::Release);
            }) as Box<dyn FnOnce() + Send>)
            .ok();

        let Some(thread) = thread else {
            // SAFETY: Both handles are owned; the null name restricts STOP to trace_handle.
            unsafe {
                let _ = CloseTrace(open_handle);
                let mut cleanup_buf = build_trace_properties(&name);
                let _ = ControlTraceW(
                    trace_handle,
                    PCWSTR::null(),
                    cleanup_buf.as_mut_ptr().cast(),
                    EVENT_TRACE_CONTROL_STOP,
                );
            }
            return None;
        };

        Some(Self {
            name,
            trace_handle,
            open_handle,
            accumulator,
            thread: Some(thread),
        })
    }

    pub fn is_active(&self) -> bool {
        self.accumulator.active.load(Ordering::Acquire)
    }

    fn query_lost_counters(&self) -> Option<EtwLostCounters> {
        let mut query_buf = build_trace_properties(&self.name);
        // SAFETY: trace_handle is an active owned session handle and query_buf holds a valid EVENT_TRACE_PROPERTIES buffer.
        let err = unsafe {
            ControlTraceW(
                self.trace_handle,
                PCWSTR::null(),
                query_buf.as_mut_ptr().cast(),
                EVENT_TRACE_CONTROL_QUERY,
            )
        };
        if err != ERROR_SUCCESS {
            return None;
        }
        // SAFETY: query_buf is at least size_of::<EVENT_TRACE_PROPERTIES>() bytes and was populated by ControlTraceW.
        let props = unsafe {
            std::ptr::read_unaligned(query_buf.as_ptr().cast::<EVENT_TRACE_PROPERTIES>())
        };
        Some(EtwLostCounters {
            events_lost: props.EventsLost,
            log_buffers_lost: props.LogBuffersLost,
            real_time_buffers_lost: props.RealTimeBuffersLost,
        })
    }

    pub fn take_rates(&self, elapsed_secs: f64) -> EtwRates {
        let lost = self.query_lost_counters();
        self.accumulator.take_rates_with_lost(elapsed_secs, lost)
    }
}

impl Drop for EtwCollector {
    fn drop(&mut self) {
        self.accumulator.active.store(false, Ordering::Release);
        let mut stop_buf = build_trace_properties(&self.name);
        // SAFETY: The handle is owned; a null name prevents stopping another named session.
        let _ = unsafe {
            ControlTraceW(
                self.trace_handle,
                PCWSTR::null(),
                stop_buf.as_mut_ptr().cast(),
                EVENT_TRACE_CONTROL_STOP,
            )
        };
        if self.open_handle.Value != INVALID_PROCESSTRACE_HANDLE {
            // SAFETY: open_handle was opened by OpenTraceW and is closed once.
            let _ = unsafe { CloseTrace(self.open_handle) };
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collectors_in_the_same_session_get_distinct_names_concurrently() {
        let names: std::collections::HashSet<_> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..8).map(|_| scope.spawn(|| session_name(1))).collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert_eq!(names.len(), 8);
    }

    #[test]
    fn trace_names_and_property_buffers_are_session_scoped() {
        let a = session_name(1);
        let b = session_name(2);
        assert_ne!(a, b);
        assert_eq!(a.last(), Some(&0));
        assert!(
            String::from_utf16_lossy(&a[..a.len() - 1])
                .starts_with(&format!("VeltKernelTelemetry-1-{}-", std::process::id()))
        );
        assert_ne!(a, session_name(1));
        let properties = build_trace_properties(&a);
        assert_eq!(
            properties.len(),
            size_of::<EVENT_TRACE_PROPERTIES>() + a.len() * 2
        );
    }

    #[test]
    fn disk_completion_uses_issuing_thread_not_completion_pid() {
        for (version, is_32_bit, offset, length) in [(2, true, 40, 44), (3, false, 48, 52)] {
            let mut payload = vec![0; length];
            payload[8..12].copy_from_slice(&65536_u32.to_le_bytes());
            payload[offset..offset + 4].copy_from_slice(&77_u32.to_le_bytes());
            for opcode in [10, 11] {
                let event = parse_event_payload(
                    &DISK_IO_GUID,
                    opcode,
                    version,
                    is_32_bit,
                    u32::MAX,
                    u32::MAX,
                    &payload,
                )
                .unwrap();
                assert_eq!(
                    event,
                    EtwMetricEvent::DiskIo {
                        tid: Some(77),
                        irp: 0,
                        bytes: 65536
                    }
                );
                let acc = EtwAccumulator::default();
                acc.active.store(true, Ordering::Release);
                let _ = acc.take_rates(0.0);
                acc.record(EtwMetricEvent::Thread {
                    tid: 77,
                    pid: 4242,
                    ended: false,
                });
                acc.record(event);
                let rates = acc.take_rates(2.0);
                assert!(rates.disk_valid);
                assert_eq!(rates.disk_rate(4242, 999), 32768);
                assert_eq!(rates.disk_rate(4, 999), 0);
            }
            for len in 0..(if is_32_bit { 32 } else { 40 }) {
                assert!(
                    parse_event_payload(
                        &DISK_IO_GUID,
                        10,
                        version,
                        is_32_bit,
                        123,
                        u32::MAX,
                        &payload[..len]
                    )
                    .is_none()
                );
            }
        }
    }

    #[test]
    fn disk_init_correlates_older_completion_and_outlives_thread_exit() {
        let acc = EtwAccumulator::default();
        acc.active.store(true, Ordering::Release);
        let _ = acc.take_rates(0.0);
        let init = parse_event_payload(&DISK_IO_GUID, 12, 2, false, 42, 77, &123_u64.to_le_bytes())
            .unwrap();
        acc.record(init);
        acc.record(EtwMetricEvent::Thread {
            tid: 77,
            pid: 42,
            ended: true,
        });
        let mut payload = [0; 48];
        payload[8..12].copy_from_slice(&1024_u32.to_le_bytes());
        payload[32..40].copy_from_slice(&123_u64.to_le_bytes());
        acc.record(
            parse_event_payload(&DISK_IO_GUID, 11, 2, false, u32::MAX, u32::MAX, &payload).unwrap(),
        );
        assert_eq!(acc.take_rates(1.0).disk_rate(42, 999), 1024);
    }

    #[test]
    fn disk_init_resolves_unknown_pid_from_versioned_thread_id() {
        for (version, is_32_bit, header_tid) in
            [(2, false, 77), (3, false, u32::MAX), (3, true, u32::MAX)]
        {
            let acc = EtwAccumulator::default();
            acc.active.store(true, Ordering::Release);
            let _ = acc.take_rates(0.0);
            acc.record(EtwMetricEvent::Thread {
                tid: 77,
                pid: 42,
                ended: false,
            });
            let mut payload = [0; 12];
            payload[..4].copy_from_slice(&123_u32.to_le_bytes());
            let tid_offset = if is_32_bit { 4 } else { 8 };
            payload[tid_offset..tid_offset + 4].copy_from_slice(&77_u32.to_le_bytes());
            let init = parse_event_payload(
                &DISK_IO_GUID,
                13,
                version,
                is_32_bit,
                u32::MAX,
                header_tid,
                &payload,
            )
            .unwrap();
            acc.record(init);
            acc.record(EtwMetricEvent::Thread {
                tid: 77,
                pid: 42,
                ended: true,
            });
            acc.record(EtwMetricEvent::DiskIo {
                tid: None,
                irp: 123,
                bytes: 4096,
            });
            assert_eq!(acc.take_rates(1.0).disk_rate(42, 0), 4096);
        }
    }

    #[test]
    fn unknown_init_does_not_reuse_an_old_irp_owner() {
        let acc = EtwAccumulator::default();
        acc.active.store(true, Ordering::Release);
        let _ = acc.take_rates(0.0);
        acc.record(EtwMetricEvent::DiskInit {
            irp: 123,
            pid: 42,
            tid: None,
        });
        acc.record(EtwMetricEvent::DiskInit {
            irp: 123,
            pid: u32::MAX,
            tid: None,
        });
        acc.record(EtwMetricEvent::DiskIo {
            tid: None,
            irp: 123,
            bytes: 4096,
        });
        let rates = acc.take_rates(1.0);
        assert!(!rates.disk_valid);
        assert!(rates.by_pid.is_empty());
    }

    #[test]
    fn disk_validity_depends_on_session_health_and_priming_not_current_tick_bytes() {
        let acc = EtwAccumulator::default();
        // Inactive session is never disk_valid.
        assert!(!acc.take_rates(1.0).disk_valid);

        // Active session: first drain primes it and returns disk_valid = false.
        acc.active.store(true, Ordering::Release);
        acc.record(EtwMetricEvent::NetIo {
            pid: 42,
            bytes: 1000,
        });
        assert_eq!(acc.take_rates(1.0).disk_rate(42, 123), 123);

        // Primed active session: active disk tick is valid.
        acc.record_disk(42, 1000);
        let active_tick = acc.take_rates(1.0);
        assert!(active_tick.disk_valid);
        assert_eq!(active_tick.disk_rate(42, 123), 1000);

        // Quiet tick with 0 disk bytes STILL stays disk_valid = true (no fallback to NT 123).
        let quiet_tick = acc.take_rates(1.0);
        assert!(quiet_tick.disk_valid);
        assert_eq!(quiet_tick.disk_rate(42, 123), 0);

        // Micro-window dt (< MIN_RATE_DT_SECS) is rejected.
        acc.record_disk(42, 1000);
        assert!(!acc.take_rates(0.01).disk_valid);

        // Unattributed disk I/O invalidates only that tick.
        acc.record_disk(42, 1000);
        acc.record(EtwMetricEvent::DiskIo {
            tid: Some(999),
            irp: 0,
            bytes: 100,
        });
        assert_eq!(acc.take_rates(1.0).disk_rate(42, 123), 123);

        // Non-finite dt is rejected.
        acc.record_disk(42, 1000);
        assert!(!acc.take_rates(f64::NAN).disk_valid);

        // Stopped session becomes invalid again.
        acc.active.store(false, Ordering::Release);
        assert!(!acc.take_rates(1.0).disk_valid);
    }

    #[test]
    fn thread_lifecycle_handles_versions_and_tid_reuse() {
        let acc = EtwAccumulator::default();
        acc.active.store(true, Ordering::Release);
        let _ = acc.take_rates(0.0);
        for version in [0, 1, 2, 3] {
            let values = if version == 0 { [77_u32, 42] } else { [42, 77] };
            let payload: Vec<_> = values.into_iter().flat_map(u32::to_le_bytes).collect();
            let event = parse_event_payload(
                &THREAD_GUID,
                3,
                version,
                false,
                u32::MAX,
                u32::MAX,
                &payload,
            )
            .unwrap();
            acc.record(event);
            acc.record(EtwMetricEvent::DiskIo {
                tid: Some(77),
                irp: 0,
                bytes: 100,
            });
            assert_eq!(acc.take_rates(1.0).disk_rate(42, 0), 100);
            acc.record(EtwMetricEvent::Thread {
                tid: 77,
                pid: 88,
                ended: false,
            });
            acc.record(EtwMetricEvent::Thread {
                tid: 77,
                pid: 42,
                ended: true,
            });
            acc.record(EtwMetricEvent::DiskIo {
                tid: Some(77),
                irp: 0,
                bytes: 200,
            });
            assert_eq!(acc.take_rates(1.0).disk_rate(88, 0), 200);
            acc.record(EtwMetricEvent::Thread {
                tid: 77,
                pid: 88,
                ended: true,
            });
            acc.record(EtwMetricEvent::DiskIo {
                tid: Some(77),
                irp: 0,
                bytes: 200,
            });
            assert!(!acc.take_rates(1.0).disk_valid);
        }
    }

    #[test]
    fn parses_tcpip_and_udpip_v4_v6_payloads() {
        let mut payload = [0u8; 24];
        payload[0..4].copy_from_slice(&1337u32.to_le_bytes());
        payload[4..8].copy_from_slice(&1460u32.to_le_bytes());

        for guid in [&TCPIP_GUID, &UDP_IP_GUID] {
            for opcode in [10u8, 11, 26, 27] {
                assert_eq!(
                    parse_event_payload(guid, opcode, 2, false, u32::MAX, u32::MAX, &payload),
                    Some(EtwMetricEvent::NetIo {
                        pid: 1337,
                        bytes: 1460
                    })
                );
            }
            assert_eq!(
                parse_event_payload(guid, 12, 2, false, 1337, u32::MAX, &payload),
                None
            );
            assert_eq!(
                parse_event_payload(guid, 10, 2, false, 1337, u32::MAX, &payload[..7]),
                None
            );
        }

        let mut invalid_pid = payload;
        invalid_pid[0..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            parse_event_payload(&TCPIP_GUID, 10, 2, false, 100, u32::MAX, &invalid_pid),
            None
        );
    }

    #[test]
    fn computes_per_pid_disk_and_net_rates_from_accumulated_bytes() {
        let mut map = HashMap::new();
        map.insert(
            100,
            EtwProcessBytes {
                disk_bytes: 2_000_000,
                net_bytes: 500_000,
            },
        );
        let rates = compute_rates_from_bytes(&map, 2.0);
        assert_eq!(rates.get(&100), Some(&(1_000_000, 250_000)));
        assert!(compute_rates_from_bytes(&map, 0.0).is_empty());
        assert!(compute_rates_from_bytes(&map, -1.0).is_empty());
    }

    #[test]
    fn lost_events_invalidate_window_purge_pending_irps_and_recover_cleanly() {
        let acc = EtwAccumulator::default();
        acc.active.store(true, Ordering::Release);
        let zero = EtwLostCounters::default();
        // Prime window.
        let _ = acc.take_rates_with_lost(0.0, Some(zero));

        // Record an in-flight IRP and a completed disk event.
        acc.record(EtwMetricEvent::DiskInit {
            irp: 0xDEAD,
            pid: 42,
            tid: None,
        });
        acc.record(EtwMetricEvent::DiskInit {
            irp: 0xBEEF,
            pid: 42,
            tid: None,
        });
        acc.record(EtwMetricEvent::DiskIo {
            tid: None,
            irp: 0xBEEF,
            bytes: 4096,
        });

        // Lost events increase in this window -> disk_valid and net_valid become false (fallback),
        // and stale in-flight IRP 0xDEAD is purged.
        acc.record(EtwMetricEvent::NetIo {
            pid: 42,
            bytes: 2048,
        });
        let lost_one = EtwLostCounters {
            events_lost: 1,
            ..zero
        };
        let rates = acc.take_rates_with_lost(1.0, Some(lost_one));
        assert!(!rates.disk_valid);
        assert!(!rates.net_valid);
        assert_eq!(rates.disk_rate(42, 999), 999);
        assert_eq!(rates.net_rate(42, 777), 777);
        assert!(acc.data.lock().unwrap().pending_irps.is_empty());

        // Next clean window with unchanged lost counter recovers cleanly.
        acc.record(EtwMetricEvent::DiskInit {
            irp: 0xCAFE,
            pid: 42,
            tid: None,
        });
        acc.record(EtwMetricEvent::DiskIo {
            tid: None,
            irp: 0xCAFE,
            bytes: 8192,
        });
        acc.record(EtwMetricEvent::NetIo {
            pid: 42,
            bytes: 4096,
        });
        let recovered = acc.take_rates_with_lost(1.0, Some(lost_one));
        assert!(recovered.disk_valid);
        assert!(recovered.net_valid);
        assert_eq!(recovered.disk_rate(42, 999), 8192);
        assert_eq!(recovered.net_rate(42, 777), 4096);

        // RealTimeBuffersLost or LogBuffersLost increments also trigger fallback for both disk and net.
        let lost_rt = EtwLostCounters {
            real_time_buffers_lost: 1,
            ..lost_one
        };
        let rt_rates = acc.take_rates_with_lost(1.0, Some(lost_rt));
        assert!(!rt_rates.disk_valid);
        assert!(!rt_rates.net_valid);
        let lost_log = EtwLostCounters {
            log_buffers_lost: 1,
            ..lost_rt
        };
        let log_rates = acc.take_rates_with_lost(1.0, Some(lost_log));
        assert!(!log_rates.disk_valid);
        assert!(!log_rates.net_valid);
    }

    #[test]
    fn lost_events_clear_threads_map_so_recycled_tid_falls_back_instead_of_crediting_old_pid() {
        let acc = EtwAccumulator::default();
        acc.active.store(true, Ordering::Release);
        let zero = EtwLostCounters::default();
        // Prime window and map TID 99 -> PID 42.
        let _ = acc.take_rates_with_lost(0.0, Some(zero));
        acc.record(EtwMetricEvent::Thread {
            tid: 99,
            pid: 42,
            ended: false,
        });
        assert_eq!(acc.data.lock().unwrap().threads.get(&99), Some(&42));

        // Lost events increase -> threads map must be cleared alongside pending_irps.
        let lost_one = EtwLostCounters {
            events_lost: 1,
            ..zero
        };
        let lost_rates = acc.take_rates_with_lost(1.0, Some(lost_one));
        assert!(!lost_rates.disk_valid);
        assert!(acc.data.lock().unwrap().threads.is_empty());

        // In the next window, TID 99 is recycled by another process whose ThreadEnd/ThreadStart
        // were lost. DiskIo without DiskInit must trigger unattributed fallback instead of
        // misattributing I/O to stale PID 42.
        acc.record(EtwMetricEvent::DiskIo {
            tid: Some(99),
            irp: 0x1111,
            bytes: 4096,
        });
        let next_rates = acc.take_rates_with_lost(1.0, Some(lost_one));
        assert!(!next_rates.disk_valid);
        assert!(!next_rates.by_pid.contains_key(&42));
        assert_eq!(next_rates.disk_rate(42, 555), 555);
    }
}
