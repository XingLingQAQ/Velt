//! Kernel driver enumeration and kernel pool tag / big-pool diagnostics via
//! `NtQuerySystemInformation` (pure user-mode read-only queries).

use std::collections::HashMap;
use std::ffi::c_void;

use windows::Win32::Foundation::{ERROR_INVALID_DATA, ERROR_NOT_ENOUGH_MEMORY};

use crate::CoreError;
use crate::trust::{SignatureStatus, verify_process_trust};

const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xc000_0004_u32 as i32;
const SYSTEM_MODULE_INFORMATION: u32 = 11;
const SYSTEM_POOLTAG_INFORMATION: u32 = 22;
const SYSTEM_BIGPOOL_INFORMATION: u32 = 66;
const MAX_NT_QUERY_BUFFER: usize = 64 * 1024 * 1024;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(
        information_class: u32,
        information: *mut c_void,
        information_length: u32,
        return_length: *mut u32,
    ) -> i32;
}

/// Windows `RTL_PROCESS_MODULE_INFORMATION` (296 bytes on x64).
#[repr(C)]
#[derive(Clone, Copy)]
struct RtlProcessModuleInformation {
    section: usize,
    mapped_base: usize,
    image_base: usize,
    image_size: u32,
    flags: u32,
    load_order_index: u16,
    init_order_index: u16,
    load_count: u16,
    offset_to_file_name: u16,
    full_path_name: [u8; 256],
}

/// Windows `SYSTEM_POOLTAG` (40 bytes on x64).
#[repr(C)]
#[derive(Clone, Copy)]
struct SystemPoolTagRaw {
    tag: [u8; 4],
    paged_allocs: u32,
    paged_frees: u32,
    paged_used: usize,
    non_paged_allocs: u32,
    non_paged_frees: u32,
    non_paged_used: usize,
}

/// Windows `SYSTEM_BIGPOOL_ENTRY` (24 bytes on x64).
#[repr(C)]
#[derive(Clone, Copy)]
struct SystemBigPoolEntryRaw {
    virtual_address: usize,
    size_in_bytes: usize,
    tag: [u8; 4],
}

/// Loaded kernel module (`.sys` / `.dll`) entry from `SystemModuleInformation`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelDriverInfo {
    pub name: String,
    pub path: String,
    pub image_base: u64,
    pub image_size: u32,
    pub load_order_index: u16,
    pub signature_status: Option<SignatureStatus>,
    pub signer: Option<String>,
}

/// Kernel pool tag usage snapshot from `SystemPoolTagInformation`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolTagInfo {
    pub tag: String,
    pub paged_allocs: u32,
    pub paged_frees: u32,
    pub paged_used_bytes: u64,
    pub non_paged_allocs: u32,
    pub non_paged_frees: u32,
    pub non_paged_used_bytes: u64,
}

impl PoolTagInfo {
    pub const fn total_used_bytes(&self) -> u64 {
        self.paged_used_bytes
            .saturating_add(self.non_paged_used_bytes)
    }
}

/// Per-tag delta between two pool tag snapshots (used to rank suspected driver leaks).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolTagDelta {
    pub tag: String,
    pub paged_delta_bytes: i64,
    pub non_paged_delta_bytes: i64,
    pub total_delta_bytes: i64,
    pub current_total_bytes: u64,
}

/// Large kernel pool allocation entry from `SystemBigPoolInformation`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BigPoolEntry {
    pub tag: String,
    pub virtual_address: u64,
    pub size_bytes: u64,
    pub non_paged: bool,
}

fn query_nt_variable_buffer(info_class: u32, initial_len: usize) -> Result<Vec<u8>, CoreError> {
    let mut buf = vec![0u8; initial_len.clamp(4096, MAX_NT_QUERY_BUFFER)];
    for _ in 0..8 {
        let len =
            u32::try_from(buf.len()).map_err(|_| CoreError::Win32(ERROR_NOT_ENOUGH_MEMORY.0))?;
        let mut returned = 0u32;
        // SAFETY: buf provides `len` writable bytes and `returned` is a valid out pointer.
        let status = unsafe {
            NtQuerySystemInformation(info_class, buf.as_mut_ptr().cast(), len, &mut returned)
        };
        if status == STATUS_INFO_LENGTH_MISMATCH {
            let ret = returned as usize;
            if ret > MAX_NT_QUERY_BUFFER {
                return Err(CoreError::Win32(ERROR_NOT_ENOUGH_MEMORY.0));
            }
            let base = ret.max(buf.len().saturating_mul(2));
            let next_len = base.saturating_add(4096).min(MAX_NT_QUERY_BUFFER);
            if next_len <= buf.len() {
                return Err(CoreError::Win32(ERROR_NOT_ENOUGH_MEMORY.0));
            }
            buf.resize(next_len, 0);
            continue;
        }
        if status < 0 {
            return Err(CoreError::NtStatus(status));
        }
        let valid_len = (returned as usize).min(buf.len());
        buf.truncate(valid_len);
        return Ok(buf);
    }
    Err(CoreError::Win32(ERROR_NOT_ENOUGH_MEMORY.0))
}

fn normalize_kernel_module_path(raw_path: &str) -> String {
    let trimmed = raw_path.trim();
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower
        .strip_prefix(r"\systemroot\")
        .map(|r| &trimmed[trimmed.len() - r.len()..])
    {
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
        return format!(r"{sys_root}\{rest}");
    }
    if let Some(rest) = trimmed.strip_prefix(r"\??\") {
        return rest.to_owned();
    }
    trimmed.to_owned()
}

fn decode_pool_tag(raw: [u8; 4]) -> String {
    let mut s = String::with_capacity(4);
    for b in raw {
        if b.is_ascii_graphic() || b == b' ' {
            s.push(b as char);
        } else {
            s.push('?');
        }
    }
    s
}

/// Parses a raw `RTL_PROCESS_MODULES` buffer into [`KernelDriverInfo`] items.
pub(crate) fn parse_kernel_modules(buf: &[u8]) -> Result<Vec<KernelDriverInfo>, CoreError> {
    let entry_align = align_of::<RtlProcessModuleInformation>();
    let entry_size = size_of::<RtlProcessModuleInformation>();
    let header_size = entry_align.max(size_of::<u32>());
    if buf.len() < header_size {
        return Err(CoreError::Win32(ERROR_INVALID_DATA.0));
    }
    let count = u32::from_le_bytes(buf[0..4].try_into().unwrap()) as usize;
    let required = header_size
        .checked_add(count.checked_mul(entry_size).ok_or_else(invalid_data)?)
        .ok_or_else(invalid_data)?;
    if required > buf.len() {
        return Err(invalid_data());
    }

    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = header_size + i * entry_size;
        // SAFETY: `off + entry_size <= buf.len()` is verified above; read_unaligned handles any alignment.
        let raw: RtlProcessModuleInformation =
            unsafe { std::ptr::read_unaligned(buf.as_ptr().add(off).cast()) };
        let nul_pos = raw
            .full_path_name
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(raw.full_path_name.len());
        let raw_path = String::from_utf8_lossy(&raw.full_path_name[..nul_pos]).into_owned();
        let name_off = (raw.offset_to_file_name as usize).min(nul_pos);
        let name = String::from_utf8_lossy(&raw.full_path_name[name_off..nul_pos]).into_owned();
        let path = normalize_kernel_module_path(&raw_path);
        out.push(KernelDriverInfo {
            name,
            path,
            image_base: raw.image_base as u64,
            image_size: raw.image_size,
            load_order_index: raw.load_order_index,
            signature_status: None,
            signer: None,
        });
    }
    Ok(out)
}

/// Enumerates all loaded kernel modules (`.sys` drivers).
///
/// When `verify_signatures` is `true`, runs Authenticode verification via `WinVerifyTrust`
/// for each driver path that exists on disk.
pub fn enumerate_kernel_drivers(
    verify_signatures: bool,
) -> Result<Vec<KernelDriverInfo>, CoreError> {
    let buf = query_nt_variable_buffer(SYSTEM_MODULE_INFORMATION, 256 * 1024)?;
    let mut drivers = parse_kernel_modules(&buf)?;
    if verify_signatures {
        for drv in &mut drivers {
            if !drv.path.is_empty() {
                let report = verify_process_trust(&drv.path, &drv.name);
                drv.signature_status = Some(report.status);
                drv.signer = report.signer;
            }
        }
    }
    Ok(drivers)
}

/// Parses a raw `SYSTEM_POOLTAG_INFORMATION` buffer into [`PoolTagInfo`] entries.
pub(crate) fn parse_pool_tags(buf: &[u8]) -> Result<Vec<PoolTagInfo>, CoreError> {
    let entry_align = align_of::<SystemPoolTagRaw>();
    let entry_size = size_of::<SystemPoolTagRaw>();
    let header_size = entry_align.max(size_of::<u32>());
    if buf.len() < header_size {
        return Err(invalid_data());
    }
    let count = u32::from_le_bytes(buf[0..4].try_into().unwrap()) as usize;
    let required = header_size
        .checked_add(count.checked_mul(entry_size).ok_or_else(invalid_data)?)
        .ok_or_else(invalid_data)?;
    if required > buf.len() {
        return Err(invalid_data());
    }

    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = header_size + i * entry_size;
        // SAFETY: `off + entry_size <= buf.len()` is verified above.
        let raw: SystemPoolTagRaw =
            unsafe { std::ptr::read_unaligned(buf.as_ptr().add(off).cast()) };
        out.push(PoolTagInfo {
            tag: decode_pool_tag(raw.tag),
            paged_allocs: raw.paged_allocs,
            paged_frees: raw.paged_frees,
            paged_used_bytes: raw.paged_used as u64,
            non_paged_allocs: raw.non_paged_allocs,
            non_paged_frees: raw.non_paged_frees,
            non_paged_used_bytes: raw.non_paged_used as u64,
        });
    }
    out.sort_unstable_by_key(|a| std::cmp::Reverse(a.total_used_bytes()));
    Ok(out)
}

/// Queries live kernel pool tag statistics via `SystemPoolTagInformation` (class 22).
pub fn query_pool_tags() -> Result<Vec<PoolTagInfo>, CoreError> {
    let buf = query_nt_variable_buffer(SYSTEM_POOLTAG_INFORMATION, 256 * 1024)?;
    parse_pool_tags(&buf)
}

/// Computes per-tag byte growth between `prev` and `curr`, sorted descending by growth.
pub fn compute_pool_tag_deltas(prev: &[PoolTagInfo], curr: &[PoolTagInfo]) -> Vec<PoolTagDelta> {
    let prev_map: HashMap<&str, (u64, u64)> = prev
        .iter()
        .map(|p| (p.tag.as_str(), (p.paged_used_bytes, p.non_paged_used_bytes)))
        .collect();
    let mut deltas = Vec::with_capacity(curr.len());
    for c in curr {
        let (pp, pn) = prev_map.get(c.tag.as_str()).copied().unwrap_or((0, 0));
        let paged_delta = (c.paged_used_bytes as i128 - pp as i128)
            .clamp(i64::MIN as i128, i64::MAX as i128) as i64;
        let non_paged_delta = (c.non_paged_used_bytes as i128 - pn as i128)
            .clamp(i64::MIN as i128, i64::MAX as i128) as i64;
        let total_delta = paged_delta.saturating_add(non_paged_delta);
        if total_delta != 0 {
            deltas.push(PoolTagDelta {
                tag: c.tag.clone(),
                paged_delta_bytes: paged_delta,
                non_paged_delta_bytes: non_paged_delta,
                total_delta_bytes: total_delta,
                current_total_bytes: c.total_used_bytes(),
            });
        }
    }
    deltas.sort_unstable_by(|a, b| {
        b.total_delta_bytes
            .cmp(&a.total_delta_bytes)
            .then_with(|| b.current_total_bytes.cmp(&a.current_total_bytes))
    });
    deltas
}

/// Parses a raw `SYSTEM_BIGPOOL_INFORMATION` buffer into [`BigPoolEntry`] items.
pub(crate) fn parse_big_pools(buf: &[u8]) -> Result<Vec<BigPoolEntry>, CoreError> {
    let entry_align = align_of::<SystemBigPoolEntryRaw>();
    let entry_size = size_of::<SystemBigPoolEntryRaw>();
    let header_size = entry_align.max(size_of::<u32>());
    if buf.len() < header_size {
        return Err(invalid_data());
    }
    let count = u32::from_le_bytes(buf[0..4].try_into().unwrap()) as usize;
    let required = header_size
        .checked_add(count.checked_mul(entry_size).ok_or_else(invalid_data)?)
        .ok_or_else(invalid_data)?;
    if required > buf.len() {
        return Err(invalid_data());
    }

    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = header_size + i * entry_size;
        // SAFETY: `off + entry_size <= buf.len()` is verified above.
        let raw: SystemBigPoolEntryRaw =
            unsafe { std::ptr::read_unaligned(buf.as_ptr().add(off).cast()) };
        let non_paged = (raw.virtual_address & 1) != 0;
        let virtual_address = (raw.virtual_address & !1usize) as u64;
        out.push(BigPoolEntry {
            tag: decode_pool_tag(raw.tag),
            virtual_address,
            size_bytes: raw.size_in_bytes as u64,
            non_paged,
        });
    }
    out.sort_unstable_by_key(|a| std::cmp::Reverse(a.size_bytes));
    Ok(out)
}

/// Queries large kernel pool allocations via `SystemBigPoolInformation` (class 66).
pub fn query_big_pools() -> Result<Vec<BigPoolEntry>, CoreError> {
    let buf = query_nt_variable_buffer(SYSTEM_BIGPOOL_INFORMATION, 256 * 1024)?;
    parse_big_pools(&buf)
}

const fn invalid_data() -> CoreError {
    CoreError::Win32(ERROR_INVALID_DATA.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_audit_x64_abi_layouts_and_parsers_match_windows_spec() {
        #[cfg(target_pointer_width = "64")]
        {
            assert_eq!(size_of::<RtlProcessModuleInformation>(), 296);
            assert_eq!(
                std::mem::offset_of!(RtlProcessModuleInformation, image_base),
                16
            );
            assert_eq!(
                std::mem::offset_of!(RtlProcessModuleInformation, image_size),
                24
            );
            assert_eq!(
                std::mem::offset_of!(RtlProcessModuleInformation, offset_to_file_name),
                38
            );
            assert_eq!(
                std::mem::offset_of!(RtlProcessModuleInformation, full_path_name),
                40
            );

            assert_eq!(size_of::<SystemPoolTagRaw>(), 40);
            assert_eq!(std::mem::offset_of!(SystemPoolTagRaw, paged_used), 16);
            assert_eq!(std::mem::offset_of!(SystemPoolTagRaw, non_paged_used), 32);

            assert_eq!(size_of::<SystemBigPoolEntryRaw>(), 24);
            assert_eq!(
                std::mem::offset_of!(SystemBigPoolEntryRaw, size_in_bytes),
                8
            );
            assert_eq!(std::mem::offset_of!(SystemBigPoolEntryRaw, tag), 16);
        }

        // Construct a 1-entry RTL_PROCESS_MODULES fixture.
        let mut mod_buf = vec![0u8; 8 + size_of::<RtlProcessModuleInformation>()];
        mod_buf[0..4].copy_from_slice(&1u32.to_le_bytes());
        let entry_off = align_of::<RtlProcessModuleInformation>().max(4);
        mod_buf[entry_off + 16..entry_off + 24]
            .copy_from_slice(&0xffff_f800_0000_1000u64.to_le_bytes());
        mod_buf[entry_off + 24..entry_off + 28].copy_from_slice(&0x20000u32.to_le_bytes());
        let sample_path = br"\SystemRoot\system32\ntoskrnl.exe";
        mod_buf[entry_off + 38..entry_off + 40].copy_from_slice(&21u16.to_le_bytes());
        mod_buf[entry_off + 40..entry_off + 40 + sample_path.len()].copy_from_slice(sample_path);

        let mods = parse_kernel_modules(&mod_buf).unwrap();
        assert_eq!(mods.len(), 1);
        assert_eq!(mods[0].name, "ntoskrnl.exe");
        assert_eq!(mods[0].image_base, 0xffff_f800_0000_1000);
        assert_eq!(mods[0].image_size, 0x20000);
        assert!(mods[0].path.ends_with(r"\system32\ntoskrnl.exe"));

        // Truncated buffer rejected.
        assert!(parse_kernel_modules(&mod_buf[..mod_buf.len() - 1]).is_err());

        // Construct a 1-entry SYSTEM_BIGPOOL_INFORMATION fixture (non-paged bit = 1).
        let bp_off = align_of::<SystemBigPoolEntryRaw>().max(4);
        let mut bp_buf = vec![0u8; bp_off + size_of::<SystemBigPoolEntryRaw>()];
        bp_buf[0..4].copy_from_slice(&1u32.to_le_bytes());
        bp_buf[bp_off..bp_off + 8].copy_from_slice(&0xffff_a000_0001_0001u64.to_le_bytes());
        bp_buf[bp_off + 8..bp_off + 16].copy_from_slice(&0x4000u64.to_le_bytes());
        bp_buf[bp_off + 16..bp_off + 20].copy_from_slice(b"Velt");

        let bps = parse_big_pools(&bp_buf).unwrap();
        assert_eq!(bps.len(), 1);
        assert_eq!(bps[0].tag, "Velt");
        assert_eq!(bps[0].virtual_address, 0xffff_a000_0001_0000);
        assert_eq!(bps[0].size_bytes, 0x4000);
        assert!(bps[0].non_paged);
    }

    #[test]
    fn pool_tag_deltas_rank_growing_tags_first() {
        let prev = vec![PoolTagInfo {
            tag: "Leak".to_owned(),
            paged_allocs: 10,
            paged_frees: 0,
            paged_used_bytes: 1024,
            non_paged_allocs: 10,
            non_paged_frees: 0,
            non_paged_used_bytes: 4096,
        }];
        let curr = vec![
            PoolTagInfo {
                tag: "Leak".to_owned(),
                paged_allocs: 20,
                paged_frees: 0,
                paged_used_bytes: 1024,
                non_paged_allocs: 30,
                non_paged_frees: 0,
                non_paged_used_bytes: 16384,
            },
            PoolTagInfo {
                tag: "NewT".to_owned(),
                paged_allocs: 1,
                paged_frees: 0,
                paged_used_bytes: 2048,
                non_paged_allocs: 0,
                non_paged_frees: 0,
                non_paged_used_bytes: 0,
            },
        ];
        let deltas = compute_pool_tag_deltas(&prev, &curr);
        assert_eq!(deltas.len(), 2);
        assert_eq!(deltas[0].tag, "Leak");
        assert_eq!(deltas[0].non_paged_delta_bytes, 12288);
        assert_eq!(deltas[1].tag, "NewT");
        assert_eq!(deltas[1].total_delta_bytes, 2048);
    }

    #[test]
    fn live_kernel_driver_enumeration_returns_ntoskrnl() {
        let drivers =
            enumerate_kernel_drivers(false).expect("SystemModuleInformation should succeed");
        assert!(!drivers.is_empty());
        assert!(
            drivers
                .iter()
                .any(|d| d.name.eq_ignore_ascii_case("ntoskrnl.exe"))
        );
    }

    #[test]
    fn live_kernel_audit_and_etw_end_to_end_probe() {
        // 1. Live driver enumeration with signature verification.
        let drivers =
            enumerate_kernel_drivers(true).expect("enumerate_kernel_drivers(true) should succeed");
        assert!(!drivers.is_empty(), "expected loaded kernel drivers");
        let signed_count = drivers
            .iter()
            .filter(|d| matches!(d.signature_status, Some(crate::SignatureStatus::Verified)))
            .count();
        eprintln!(
            "[KERNEL PROBE] drivers: total={}, verified_signed={}",
            drivers.len(),
            signed_count
        );

        // 2. Live Pool Tag query + delta computation across two consecutive snapshots.
        let tags_a = query_pool_tags().expect("query_pool_tags #1 should succeed");
        assert!(!tags_a.is_empty(), "expected non-empty pool tags");
        let _alloc = vec![0u8; 65536];
        let tags_b = query_pool_tags().expect("query_pool_tags #2 should succeed");
        assert!(!tags_b.is_empty());
        let deltas = compute_pool_tag_deltas(&tags_a, &tags_b);
        let total_pool_bytes: u64 = tags_b.iter().map(|t| t.total_used_bytes()).sum();
        eprintln!(
            "[KERNEL PROBE] pool_tags: count={}, total_mb={:.1}, deltas={}",
            tags_b.len(),
            total_pool_bytes as f64 / (1024.0 * 1024.0),
            deltas.len()
        );

        // 3. Live Big Pool query.
        let big_pools = query_big_pools().expect("query_big_pools should succeed");
        assert!(!big_pools.is_empty(), "expected non-empty big pools");
        let non_paged_big = big_pools.iter().filter(|b| b.non_paged).count();
        eprintln!(
            "[KERNEL PROBE] big_pools: count={}, non_paged={}",
            big_pools.len(),
            non_paged_big
        );

        // 4. Live ETW start/snapshot/stop probe (succeeds when elevated; returns AccessDenied gracefully otherwise).
        let flags = crate::plus::etw_diag_flags::DPC
            | crate::plus::etw_diag_flags::INTERRUPT
            | crate::plus::etw_diag_flags::CSWITCH
            | crate::plus::etw_diag_flags::PROCESS;
        match crate::plus::start_etw_diag(flags, 5_000) {
            Ok(()) => {
                std::thread::sleep(std::time::Duration::from_millis(1300));
                let snap = crate::plus::snapshot_etw_diag();
                crate::plus::stop_etw_diag();
                let top_drv = snap
                    .dpc_isr_top
                    .first()
                    .map(|d| {
                        format!(
                            "{} (dpc={} max={}us)",
                            d.driver_name, d.dpc_count, d.dpc_max_us
                        )
                    })
                    .unwrap_or_else(|| "none".to_owned());
                let top_proc = snap
                    .process_activity_top
                    .first()
                    .map(|p| format!("pid={} csw={}", p.pid, p.context_switches))
                    .unwrap_or_else(|| "none".to_owned());
                eprintln!(
                    "[KERNEL PROBE] etw: active={}, events={}, lost={}, drivers={}, procs={}, top_drv={}, top_proc={}",
                    snap.active,
                    snap.total_events,
                    snap.events_lost,
                    snap.dpc_isr_top.len(),
                    snap.process_activity_top.len(),
                    top_drv,
                    top_proc
                );
                assert!(snap.active);
                assert!(
                    snap.total_events > 0,
                    "expected real-time ETW events after 1.3s flush"
                );
                assert!(
                    snap.process_activity_top
                        .iter()
                        .all(|p| p.pid != 0 && p.pid != u32::MAX),
                    "sentinel PID (0 or u32::MAX) must not leak into process activity"
                );
            }
            Err(e) => {
                eprintln!("[KERNEL PROBE] etw direct start (non-elevated expected): {e}");
            }
        }
    }
}
