//! Adapter counters, default egress lookup, and per-process TCP telemetry.

use std::collections::HashMap;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, ERROR_NOT_ENOUGH_MEMORY,
};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetBestInterfaceEx, GetExtendedTcpTable, GetIfTable2, GetPerTcp6ConnectionEStats,
    GetPerTcpConnectionEStats, IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, MIB_IF_ROW2,
    MIB_TCP_STATE_LISTEN, MIB_TCP6ROW, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID,
    MIB_TCPROW_LH, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, SetPerTcp6ConnectionEStats,
    SetPerTcpConnectionEStats, TCP_ESTATS_DATA_ROD_v0, TCP_ESTATS_DATA_RW_v0,
    TCP_TABLE_OWNER_PID_CONNECTIONS, TcpConnectionEstatsData,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, SOCKADDR_IN, SOCKADDR_IN6, SOCKADDR_INET,
};

use crate::{CoreError, RateStatus, decode_utf16_nul, win32_error};

const HARDWARE_INTERFACE: u8 = 1;
const FILTER_INTERFACE: u8 = 2;

const VIRTUAL_ADAPTER_KEYWORDS: &[&str] = &[
    "vethernet",
    "virtual",
    "wsl",
    "vmware",
    "hyper-v",
    "wi-fi direct",
    "hosted network",
    "meta",
    "mihomo",
    "clash",
    "tailscale",
    "wireguard",
    "wintun",
    "tap-windows",
    "sing-box",
    "tun",
];

pub(crate) fn is_virtual_adapter_name(name: &str, description: &str) -> bool {
    let name_lower = name.to_ascii_lowercase();
    let desc_lower = description.to_ascii_lowercase();
    VIRTUAL_ADAPTER_KEYWORDS
        .iter()
        .any(|kw| name_lower.contains(kw) || desc_lower.contains(kw))
}

#[derive(Clone, Copy, Default)]
pub(super) struct NetworkCounters {
    rx_bytes: u64,
    tx_bytes: u64,
}

pub(super) struct CollectedAdapter {
    pub(super) luid: u64,
    pub(super) name: String,
    pub(super) description: String,
    pub(super) is_hardware: bool,
    pub(super) is_default_egress: bool,
    pub(super) counters: NetworkCounters,
    pub(super) link_speed_bps: u64,
}

impl NetworkCounters {
    /// A total is meaningful only when both counters cover the same interval above the minimum dt.
    pub(super) fn comparable_rates(
        &self,
        previous: Option<&Self>,
        elapsed_secs: f64,
    ) -> Option<(u64, u64)> {
        let p = previous?;
        (elapsed_secs.is_finite()
            && elapsed_secs >= crate::MIN_RATE_DT_SECS
            && self.rx_bytes >= p.rx_bytes
            && self.tx_bytes >= p.tx_bytes)
            .then(|| self.rates(previous, elapsed_secs))
    }

    pub(super) fn rates(&self, previous: Option<&Self>, elapsed_secs: f64) -> (u64, u64) {
        let Some(previous) = previous else {
            return (0, 0);
        };
        if !elapsed_secs.is_finite() || elapsed_secs < crate::MIN_RATE_DT_SECS {
            return (0, 0);
        }
        (
            (self.rx_bytes.saturating_sub(previous.rx_bytes) as f64 / elapsed_secs) as u64,
            (self.tx_bytes.saturating_sub(previous.tx_bytes) as f64 / elapsed_secs) as u64,
        )
    }
}

pub(super) fn collect_adapters() -> Result<Vec<CollectedAdapter>, CoreError> {
    let mut table = std::ptr::null_mut();
    // SAFETY: table is writable; success returns an owned MIB_IF_TABLE2 allocation.
    unsafe { GetIfTable2(&mut table) }
        .ok()
        .map_err(win32_error)?;
    // SAFETY: GetIfTable2 supplies NumEntries aligned rows; the allocation is still live.
    let rows = unsafe {
        std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        )
    };
    let adapters = summarize_adapters(rows, default_egress_index());
    // SAFETY: table is owned here, no longer borrowed, and freed exactly once.
    unsafe { FreeMibTable(table.cast()) };
    Ok(adapters)
}

fn default_egress_index() -> Option<u32> {
    default_egress_index_with(|destination, index| {
        // SAFETY: destination holds a family-tagged socket address; index is writable for this call.
        unsafe { GetBestInterfaceEx(std::ptr::from_ref(destination).cast(), index) }
    })
}

fn default_egress_index_with(
    mut query: impl FnMut(&SOCKADDR_INET, &mut u32) -> u32,
) -> Option<u32> {
    // Unspecified destinations select the default route without sending traffic; prefer IPv4.
    let destinations = [
        SOCKADDR_INET {
            Ipv4: SOCKADDR_IN {
                sin_family: AF_INET,
                ..Default::default()
            },
        },
        SOCKADDR_INET {
            Ipv6: SOCKADDR_IN6 {
                sin6_family: AF_INET6,
                ..Default::default()
            },
        },
    ];
    for destination in &destinations {
        let mut index = 0;
        if query(destination, &mut index) == 0 && index != 0 {
            return Some(index);
        }
    }
    None
}

fn summarize_adapters(rows: &[MIB_IF_ROW2], default_index: Option<u32>) -> Vec<CollectedAdapter> {
    let mut adapters: Vec<CollectedAdapter> = rows
        .iter()
        .filter(|row| {
            row.OperStatus == IfOperStatusUp
                && row.Type != IF_TYPE_SOFTWARE_LOOPBACK
                && (row.Type != IF_TYPE_TUNNEL || default_index == Some(row.InterfaceIndex))
                && (row.InterfaceAndOperStatusFlags._bitfield & FILTER_INTERFACE == 0)
        })
        .map(|row| {
            // SAFETY: NET_LUID_LH is a POD C union whose Value field is always valid to read.
            let luid = unsafe { row.InterfaceLuid.Value };
            let description = decode_utf16_nul(&row.Description);
            let alias = decode_utf16_nul(&row.Alias);
            let name = if alias.is_empty() {
                description.clone()
            } else {
                alias
            };
            let hw_flag = row.InterfaceAndOperStatusFlags._bitfield & HARDWARE_INTERFACE != 0;
            CollectedAdapter {
                luid,
                name: name.clone(),
                description: description.clone(),
                is_hardware: hw_flag && !is_virtual_adapter_name(&name, &description),
                is_default_egress: default_index == Some(row.InterfaceIndex),
                counters: NetworkCounters {
                    rx_bytes: row.InOctets,
                    tx_bytes: row.OutOctets,
                },
                link_speed_bps: row.ReceiveLinkSpeed.max(row.TransmitLinkSpeed),
            }
        })
        .collect();
    adapters.sort_unstable_by(|a, b| {
        b.is_hardware
            .cmp(&a.is_hardware)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.luid.cmp(&b.luid))
    });
    adapters
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct TcpConnKey {
    pid: u32,
    local_port: u32,
    remote_port: u32,
    local_addr: [u8; 16],
    remote_addr: [u8; 16],
    is_v6: bool,
}

#[derive(Default)]
pub(super) struct ProcessNetTracker {
    buf: Vec<u8>,
    prev_conns: HashMap<TcpConnKey, u64>,
    curr_conns: HashMap<TcpConnKey, u64>,
    rates_by_pid: HashMap<u32, u64>,
    primed: bool,
    coverage: TcpCoverage,
}

#[derive(Default)]
struct TcpCoverage {
    families: u8,
    exceptions: HashMap<u32, RateStatus>,
    access_denied: bool,
}

pub(super) struct ProcessNetSample<'a> {
    pub(super) rates: &'a HashMap<u32, u64>,
    pub(super) pending: bool,
    pub(super) status: RateStatus,
    pub(super) exceptions: &'a HashMap<u32, RateStatus>,
    pub(super) access_denied: bool,
}

fn note_estats_status(access_denied: &mut bool, status: u32) {
    *access_denied |= status == ERROR_ACCESS_DENIED.0;
}

impl TcpCoverage {
    fn clear(&mut self) {
        self.families = 0;
        self.exceptions.clear();
        self.access_denied = false;
    }
    fn failed(&mut self, pid: u32, status: u32) {
        note_estats_status(&mut self.access_denied, status);
        if status == 0 {
            self.exceptions.entry(pid).or_insert(RateStatus::Pending);
        } else {
            self.exceptions.insert(pid, RateStatus::Unavailable);
        }
    }
}

impl ProcessNetTracker {
    pub(super) fn reset(&mut self) {
        self.prev_conns.clear();
        self.curr_conns.clear();
        self.rates_by_pid.clear();
        self.coverage.clear();
        self.primed = false;
    }

    pub(super) fn sample(&mut self, elapsed_secs: f64) -> ProcessNetSample<'_> {
        self.curr_conns.clear();
        self.rates_by_pid.clear();
        self.coverage.clear();
        let valid_elapsed = elapsed_secs.is_finite() && elapsed_secs >= crate::MIN_RATE_DT_SECS;
        let can_accumulate = self.primed && valid_elapsed;
        let rw_enable = TCP_ESTATS_DATA_RW_v0 {
            EnableCollection: true,
        };

        for family in [AF_INET.0 as u32, AF_INET6.0 as u32] {
            let data = match query_tcp_connections(&mut self.buf, family) {
                Ok(len) => self.buf.get(..len),
                Err(CoreError::Win32(code)) => {
                    note_estats_status(&mut self.coverage.access_denied, code);
                    None
                }
                Err(_) => None,
            };
            let Some(data) = data else { continue };
            let collect = if family == AF_INET.0 as u32 {
                Self::collect_v4
            } else {
                Self::collect_v6
            };
            if collect(
                data,
                &rw_enable,
                &self.prev_conns,
                &mut self.curr_conns,
                &mut self.rates_by_pid,
                can_accumulate,
                &mut self.coverage,
            ) {
                self.coverage.families += 1;
            }
        }

        self.finish_sample(elapsed_secs, can_accumulate)
    }

    fn finish_sample(&mut self, elapsed_secs: f64, can_accumulate: bool) -> ProcessNetSample<'_> {
        if can_accumulate {
            for rate in self.rates_by_pid.values_mut() {
                *rate = (*rate as f64 / elapsed_secs) as u64;
            }
        } else {
            self.rates_by_pid.clear();
        }
        std::mem::swap(&mut self.prev_conns, &mut self.curr_conns);
        self.primed = self.coverage.families != 0;
        let status = match self.coverage.families {
            0 => RateStatus::Unavailable,
            _ if !can_accumulate => RateStatus::Pending,
            1 => RateStatus::Partial,
            _ => RateStatus::Ready,
        };
        for (pid, quality) in &mut self.coverage.exceptions {
            if self.rates_by_pid.contains_key(pid) {
                *quality = RateStatus::Partial;
            }
        }
        ProcessNetSample {
            rates: &self.rates_by_pid,
            pending: status == RateStatus::Pending,
            status,
            exceptions: &self.coverage.exceptions,
            access_denied: self.coverage.access_denied,
        }
    }

    #[cfg(test)]
    pub(crate) fn sample_entries(
        &mut self,
        elapsed_secs: f64,
        entries: &[(u32, u32, u64)],
    ) -> ProcessNetSample<'_> {
        self.curr_conns.clear();
        self.rates_by_pid.clear();
        self.coverage.clear();
        let valid_elapsed = elapsed_secs.is_finite() && elapsed_secs >= crate::MIN_RATE_DT_SECS;
        let can_accumulate = self.primed && valid_elapsed;
        self.coverage.families = 2;
        for &(pid, local_port, total) in entries {
            let key = TcpConnKey {
                pid,
                local_port,
                remote_port: 443,
                local_addr: [0; 16],
                remote_addr: [0; 16],
                is_v6: false,
            };
            if can_accumulate && let Some(&prev) = self.prev_conns.get(&key) {
                let delta = total.saturating_sub(prev);
                if delta > 0 {
                    *self.rates_by_pid.entry(pid).or_insert(0) += delta;
                }
            }
            self.curr_conns.insert(key, total);
        }
        self.finish_sample(elapsed_secs, can_accumulate)
    }

    fn collect_v4(
        data: &[u8],
        rw_enable: &TCP_ESTATS_DATA_RW_v0,
        prev_conns: &HashMap<TcpConnKey, u64>,
        curr_conns: &mut HashMap<TcpConnKey, u64>,
        bytes_by_pid: &mut HashMap<u32, u64>,
        accumulate: bool,
        coverage: &mut TcpCoverage,
    ) -> bool {
        if data.len() < size_of::<u32>() {
            return false;
        }
        let count = u32::from_ne_bytes([data[0], data[1], data[2], data[3]]) as usize;
        let header = std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table);
        let row_size = size_of::<MIB_TCPROW_OWNER_PID>();
        let Some(needed) = count
            .checked_mul(row_size)
            .and_then(|n| header.checked_add(n))
        else {
            return false;
        };
        if data.len() < needed {
            return false;
        }
        for i in 0..count {
            // SAFETY: bounds checked above; read_unaligned handles any alignment.
            let row = unsafe {
                data.as_ptr()
                    .add(header + i * row_size)
                    .cast::<MIB_TCPROW_OWNER_PID>()
                    .read_unaligned()
            };
            if row.dwState == MIB_TCP_STATE_LISTEN.0 as u32 || row.dwOwningPid == 0 {
                continue;
            }
            let mut tcp_row = MIB_TCPROW_LH::default();
            tcp_row.Anonymous.dwState = row.dwState;
            tcp_row.dwLocalAddr = row.dwLocalAddr;
            tcp_row.dwLocalPort = row.dwLocalPort;
            tcp_row.dwRemoteAddr = row.dwRemoteAddr;
            tcp_row.dwRemotePort = row.dwRemotePort;

            let mut rw = TCP_ESTATS_DATA_RW_v0::default();
            let mut rod = TCP_ESTATS_DATA_ROD_v0::default();
            // SAFETY: tcp_row, rw, and rod are valid stack structs sized to their exact types.
            let status = unsafe {
                GetPerTcpConnectionEStats(
                    &tcp_row,
                    TcpConnectionEstatsData,
                    Some(std::slice::from_raw_parts_mut(
                        (&mut rw as *mut TCP_ESTATS_DATA_RW_v0).cast::<u8>(),
                        size_of::<TCP_ESTATS_DATA_RW_v0>(),
                    )),
                    0,
                    None,
                    0,
                    Some(std::slice::from_raw_parts_mut(
                        (&mut rod as *mut TCP_ESTATS_DATA_ROD_v0).cast::<u8>(),
                        size_of::<TCP_ESTATS_DATA_ROD_v0>(),
                    )),
                    0,
                )
            };
            if status != 0 {
                coverage.failed(row.dwOwningPid, status);
                continue;
            }
            if !rw.EnableCollection {
                // SAFETY: tcp_row and rw_enable have the exact EStats layouts and remain live during the call.
                let status = unsafe {
                    SetPerTcpConnectionEStats(
                        &tcp_row,
                        TcpConnectionEstatsData,
                        std::slice::from_raw_parts(
                            (rw_enable as *const TCP_ESTATS_DATA_RW_v0).cast::<u8>(),
                            size_of::<TCP_ESTATS_DATA_RW_v0>(),
                        ),
                        0,
                        0,
                    )
                };
                coverage.failed(row.dwOwningPid, status);
                continue;
            }

            let mut la = [0u8; 16];
            la[..4].copy_from_slice(&row.dwLocalAddr.to_ne_bytes());
            let mut ra = [0u8; 16];
            ra[..4].copy_from_slice(&row.dwRemoteAddr.to_ne_bytes());
            let key = TcpConnKey {
                pid: row.dwOwningPid,
                local_port: row.dwLocalPort,
                remote_port: row.dwRemotePort,
                local_addr: la,
                remote_addr: ra,
                is_v6: false,
            };
            let total = rod.DataBytesIn.saturating_add(rod.DataBytesOut);
            if accumulate
                && let Some(delta) = prev_conns
                    .get(&key)
                    .and_then(|prev| total.checked_sub(*prev))
            {
                let bytes = bytes_by_pid.entry(key.pid).or_default();
                *bytes = bytes.saturating_add(delta);
            } else {
                coverage.failed(key.pid, 0);
            }
            curr_conns.insert(key, total);
        }
        true
    }

    fn collect_v6(
        data: &[u8],
        rw_enable: &TCP_ESTATS_DATA_RW_v0,
        prev_conns: &HashMap<TcpConnKey, u64>,
        curr_conns: &mut HashMap<TcpConnKey, u64>,
        bytes_by_pid: &mut HashMap<u32, u64>,
        accumulate: bool,
        coverage: &mut TcpCoverage,
    ) -> bool {
        if data.len() < size_of::<u32>() {
            return false;
        }
        let count = u32::from_ne_bytes([data[0], data[1], data[2], data[3]]) as usize;
        let header = std::mem::offset_of!(MIB_TCP6TABLE_OWNER_PID, table);
        let row_size = size_of::<MIB_TCP6ROW_OWNER_PID>();
        let Some(needed) = count
            .checked_mul(row_size)
            .and_then(|n| header.checked_add(n))
        else {
            return false;
        };
        if data.len() < needed {
            return false;
        }
        for i in 0..count {
            // SAFETY: bounds checked above; read_unaligned handles any alignment.
            let row = unsafe {
                data.as_ptr()
                    .add(header + i * row_size)
                    .cast::<MIB_TCP6ROW_OWNER_PID>()
                    .read_unaligned()
            };
            if row.dwState == MIB_TCP_STATE_LISTEN.0 as u32 || row.dwOwningPid == 0 {
                continue;
            }
            let mut tcp_row = MIB_TCP6ROW {
                State: windows::Win32::NetworkManagement::IpHelper::MIB_TCP_STATE(
                    row.dwState as i32,
                ),
                ..Default::default()
            };
            tcp_row.LocalAddr.u.Byte = row.ucLocalAddr;
            tcp_row.dwLocalScopeId = row.dwLocalScopeId;
            tcp_row.dwLocalPort = row.dwLocalPort;
            tcp_row.RemoteAddr.u.Byte = row.ucRemoteAddr;
            tcp_row.dwRemoteScopeId = row.dwRemoteScopeId;
            tcp_row.dwRemotePort = row.dwRemotePort;

            let mut rw = TCP_ESTATS_DATA_RW_v0::default();
            let mut rod = TCP_ESTATS_DATA_ROD_v0::default();
            // SAFETY: tcp_row, rw, and rod are valid stack structs sized to their exact types.
            let status = unsafe {
                GetPerTcp6ConnectionEStats(
                    &tcp_row,
                    TcpConnectionEstatsData,
                    Some(std::slice::from_raw_parts_mut(
                        (&mut rw as *mut TCP_ESTATS_DATA_RW_v0).cast::<u8>(),
                        size_of::<TCP_ESTATS_DATA_RW_v0>(),
                    )),
                    0,
                    None,
                    0,
                    Some(std::slice::from_raw_parts_mut(
                        (&mut rod as *mut TCP_ESTATS_DATA_ROD_v0).cast::<u8>(),
                        size_of::<TCP_ESTATS_DATA_ROD_v0>(),
                    )),
                    0,
                )
            };
            if status != 0 {
                coverage.failed(row.dwOwningPid, status);
                continue;
            }
            if !rw.EnableCollection {
                // SAFETY: tcp_row and rw_enable have the exact EStats layouts and remain live during the call.
                let status = unsafe {
                    SetPerTcp6ConnectionEStats(
                        &tcp_row,
                        TcpConnectionEstatsData,
                        std::slice::from_raw_parts(
                            (rw_enable as *const TCP_ESTATS_DATA_RW_v0).cast::<u8>(),
                            size_of::<TCP_ESTATS_DATA_RW_v0>(),
                        ),
                        0,
                        0,
                    )
                };
                coverage.failed(row.dwOwningPid, status);
                continue;
            }

            let key = TcpConnKey {
                pid: row.dwOwningPid,
                local_port: row.dwLocalPort,
                remote_port: row.dwRemotePort,
                local_addr: row.ucLocalAddr,
                remote_addr: row.ucRemoteAddr,
                is_v6: true,
            };
            let total = rod.DataBytesIn.saturating_add(rod.DataBytesOut);
            if accumulate
                && let Some(delta) = prev_conns
                    .get(&key)
                    .and_then(|prev| total.checked_sub(*prev))
            {
                let bytes = bytes_by_pid.entry(key.pid).or_default();
                *bytes = bytes.saturating_add(delta);
            } else {
                coverage.failed(key.pid, 0);
            }
            curr_conns.insert(key, total);
        }
        true
    }
}

fn query_tcp_connections(buffer: &mut Vec<u8>, family: u32) -> Result<usize, CoreError> {
    loop {
        let mut length =
            u32::try_from(buffer.len()).map_err(|_| CoreError::Win32(ERROR_NOT_ENOUGH_MEMORY.0))?;
        let ptr = if buffer.is_empty() {
            None
        } else {
            Some(buffer.as_mut_ptr().cast())
        };
        // SAFETY: buffer and length are writable; TCP_TABLE_OWNER_PID_CONNECTIONS matches AF_INET/AF_INET6.
        let status = unsafe {
            GetExtendedTcpTable(
                ptr,
                &mut length,
                false,
                family,
                TCP_TABLE_OWNER_PID_CONNECTIONS,
                0,
            )
        };
        if status == 0 {
            return Ok(length as usize);
        }
        if status == ERROR_INSUFFICIENT_BUFFER.0 {
            buffer.resize(length as usize, 0);
            continue;
        }
        return Err(CoreError::Win32(status));
    }
}

#[link(name = "dnsapi")]
unsafe extern "system" {
    fn DnsFlushResolverCache() -> i32;
}

pub fn flush_dns_cache() -> Result<(), CoreError> {
    // SAFETY: DnsFlushResolverCache takes no arguments and returns nonzero BOOL on success.
    if unsafe { DnsFlushResolverCache() } != 0 {
        Ok(())
    } else {
        // SAFETY: GetLastError reads the calling thread's last Win32 error code.
        let code = unsafe { windows::Win32::Foundation::GetLastError().0 };
        match code {
            5 => Err(CoreError::AccessDenied),
            0 => Err(CoreError::Win32(1)),
            _ => Err(CoreError::Win32(code)),
        }
    }
}

#[cfg(test)]
mod tests;
