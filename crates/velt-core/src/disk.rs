//! Physical disk activity, throughput, queue length, and latency counters with per-sample validity.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{PCWSTR, s, w};

use crate::DiskSample;
use crate::disk_info::{DiskCatalog, drive_letter_bit, parse_disk_instance_number};

#[repr(C)]
#[derive(Default)]
struct PdhFmtCounterValue {
    status: u32,
    double_value: f64,
}

#[repr(C)]
struct PdhFmtCounterValueItemW {
    sz_name: *mut u16,
    fmt_value: PdhFmtCounterValue,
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
type PdhGetFormattedCounterArrayWFn = unsafe extern "system" fn(
    counter: *mut c_void,
    format: u32,
    buffer_size: *mut u32,
    item_count: *mut u32,
    item_buffer: *mut PdhFmtCounterValueItemW,
) -> u32;
type PdhCloseQueryFn = unsafe extern "system" fn(query: *mut c_void) -> u32;

const PDH_REINIT_BACKOFF: Duration = Duration::from_secs(10);

/// Queries physical disk active time (both arithmetic mean `disk_active_percent` and busiest
/// single-disk `disk_max_active_percent` from `100.0 - % Idle Time`), read/write throughput,
/// queue length, and average transfer latency across physical disks (excluding `_Total`) via
/// English PDH counters.
pub(crate) struct DiskCollector {
    pdh_lib: HMODULE,
    query: *mut c_void,
    idle_counter: *mut c_void,
    read_counter: *mut c_void,
    write_counter: *mut c_void,
    queue_counter: *mut c_void,
    latency_counter: *mut c_void,
    collect_fn: Option<PdhCollectQueryDataFn>,
    get_array_fn: Option<PdhGetFormattedCounterArrayWFn>,
    close_fn: Option<PdhCloseQueryFn>,
    array_buf: Vec<u64>,
    primed: bool,
    last_init_attempt: Option<Instant>,
}

// SAFETY: PDH query handles are only accessed by the single SystemCollector owner thread.
unsafe impl Send for DiskCollector {}

impl DiskCollector {
    pub fn new() -> Self {
        let mut collector = Self {
            pdh_lib: HMODULE::default(),
            query: std::ptr::null_mut(),
            idle_counter: std::ptr::null_mut(),
            read_counter: std::ptr::null_mut(),
            write_counter: std::ptr::null_mut(),
            queue_counter: std::ptr::null_mut(),
            latency_counter: std::ptr::null_mut(),
            collect_fn: None,
            get_array_fn: None,
            close_fn: None,
            array_buf: Vec::new(),
            primed: false,
            last_init_attempt: None,
        };
        collector.init_pdh();
        collector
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
        self.idle_counter = std::ptr::null_mut();
        self.read_counter = std::ptr::null_mut();
        self.write_counter = std::ptr::null_mut();
        self.queue_counter = std::ptr::null_mut();
        self.latency_counter = std::ptr::null_mut();
        self.collect_fn = None;
        self.get_array_fn = None;
        self.close_fn = None;
        self.primed = false;

        if self.pdh_lib.is_invalid() || self.pdh_lib.0.is_null() {
            // SAFETY: dynamically loading pdh.dll for physical disk telemetry.
            let Ok(lib) = (unsafe { LoadLibraryW(w!("pdh.dll")) }) else {
                return;
            };
            self.pdh_lib = lib;
        }
        let lib = self.pdh_lib;
        // SAFETY: resolving standard PDH functions from pdh.dll.
        unsafe {
            let (Some(open), Some(add), Some(collect), Some(get_array), Some(close)) = (
                GetProcAddress(lib, s!("PdhOpenQueryW")),
                GetProcAddress(lib, s!("PdhAddEnglishCounterW")),
                GetProcAddress(lib, s!("PdhCollectQueryData")),
                GetProcAddress(lib, s!("PdhGetFormattedCounterArrayW")),
                GetProcAddress(lib, s!("PdhCloseQuery")),
            ) else {
                return;
            };
            let open_fn: PdhOpenQueryWFn = std::mem::transmute(open);
            let add_fn: PdhAddEnglishCounterWFn = std::mem::transmute(add);
            let collect_fn: PdhCollectQueryDataFn = std::mem::transmute(collect);
            let get_array_fn: PdhGetFormattedCounterArrayWFn = std::mem::transmute(get_array);
            let close_fn: PdhCloseQueryFn = std::mem::transmute(close);

            let mut query: *mut c_void = std::ptr::null_mut();
            if open_fn(PCWSTR::null(), 0, &mut query) != 0 || query.is_null() {
                return;
            }
            let mut idle_counter: *mut c_void = std::ptr::null_mut();
            if add_fn(
                query,
                w!("\\PhysicalDisk(*)\\% Idle Time"),
                0,
                &mut idle_counter,
            ) != 0
                || idle_counter.is_null()
            {
                let _ = close_fn(query);
                return;
            }
            let add_opt = |path: PCWSTR| -> *mut c_void {
                let mut counter: *mut c_void = std::ptr::null_mut();
                if add_fn(query, path, 0, &mut counter) != 0 || counter.is_null() {
                    std::ptr::null_mut()
                } else {
                    counter
                }
            };
            let read_counter = add_opt(w!("\\PhysicalDisk(*)\\Disk Read Bytes/sec"));
            let write_counter = add_opt(w!("\\PhysicalDisk(*)\\Disk Write Bytes/sec"));
            let queue_counter = add_opt(w!("\\PhysicalDisk(*)\\Current Disk Queue Length"));
            let latency_counter = add_opt(w!("\\PhysicalDisk(*)\\Avg. Disk sec/Transfer"));

            self.query = query;
            self.idle_counter = idle_counter;
            self.read_counter = read_counter;
            self.write_counter = write_counter;
            self.queue_counter = queue_counter;
            self.latency_counter = latency_counter;
            self.collect_fn = Some(collect_fn);
            self.get_array_fn = Some(get_array_fn);
            self.close_fn = Some(close_fn);
            self.primed = false;
        }
    }

    fn read_counter_values(&mut self, counter: *mut c_void) -> Vec<(String, f64)> {
        let Some(get_array) = self.get_array_fn else {
            return Vec::new();
        };
        if counter.is_null() {
            return Vec::new();
        }
        const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
        const PDH_MORE_DATA: u32 = 0x8000_07D2;

        let mut buf_bytes: u32 = 0;
        let mut item_count: u32 = 0;
        // SAFETY: querying required buffer size for PdhGetFormattedCounterArrayW.
        // Note: on a zero-length probe Windows returns PDH_MORE_DATA with buf_bytes > 0
        // and item_count == 0, so we must NOT reject item_count == 0 here.
        let probe = unsafe {
            get_array(
                counter,
                PDH_FMT_DOUBLE,
                &mut buf_bytes,
                &mut item_count,
                std::ptr::null_mut(),
            )
        };
        if (probe != PDH_MORE_DATA && probe != 0) || buf_bytes == 0 {
            return Vec::new();
        }

        // Retry resize once if a second PDH_MORE_DATA occurs due to concurrent disk changes.
        let mut acquired = false;
        for attempt in 0..2 {
            let needed_words = (buf_bytes as usize).div_ceil(size_of::<u64>()).max(1);
            if self.array_buf.len() < needed_words {
                self.array_buf.resize(needed_words, 0);
            }
            buf_bytes = (self.array_buf.len() * size_of::<u64>()) as u32;
            item_count = 0;
            // SAFETY: array_buf is 8-byte aligned and has at least buf_bytes writable bytes.
            let status = unsafe {
                get_array(
                    counter,
                    PDH_FMT_DOUBLE,
                    &mut buf_bytes,
                    &mut item_count,
                    self.array_buf.as_mut_ptr().cast(),
                )
            };
            if status == 0 {
                acquired = item_count > 0;
                break;
            }
            if status == PDH_MORE_DATA && attempt == 0 && buf_bytes > 0 {
                continue;
            }
            break;
        }
        if !acquired || item_count == 0 {
            return Vec::new();
        }

        let byte_cap = self.array_buf.len() * size_of::<u64>();
        let items_bytes =
            (item_count as usize).saturating_mul(size_of::<PdhFmtCounterValueItemW>());
        if items_bytes > byte_cap {
            return Vec::new();
        }
        let buf_start = self.array_buf.as_ptr() as usize;
        let buf_end = buf_start + byte_cap;
        // SAFETY: PdhGetFormattedCounterArrayW populated item_count items within array_buf.
        let items = unsafe {
            std::slice::from_raw_parts(
                self.array_buf.as_ptr().cast::<PdhFmtCounterValueItemW>(),
                item_count as usize,
            )
        };
        items
            .iter()
            .filter_map(|item| {
                if !is_valid_pdh_status(item.fmt_value.status) {
                    return None;
                }
                let name = read_pdh_item_name(item.sz_name, buf_start, buf_end);
                if name.is_empty() {
                    return None;
                }
                Some((name, item.fmt_value.double_value))
            })
            .collect()
    }

    pub fn sample_disks(&mut self, catalog: Option<&DiskCatalog>) -> (f32, f32, Vec<DiskSample>) {
        // Only rebuild the entire query when required counters are missing.
        // Optional queue/latency counters may be absent on some drivers/systems.
        let missing_required = self.idle_counter.is_null()
            || self.read_counter.is_null()
            || self.write_counter.is_null();
        if self.collect_fn.is_none() || self.query.is_null() || missing_required {
            let should_retry = self
                .last_init_attempt
                .is_none_or(|t| t.elapsed() >= PDH_REINIT_BACKOFF);
            if should_retry {
                self.init_pdh();
            }
        }
        let Some(collect) = self.collect_fn else {
            return (0.0, 0.0, Vec::new());
        };
        if self.query.is_null() || self.idle_counter.is_null() {
            return (0.0, 0.0, Vec::new());
        }
        // SAFETY: query and counter are open PDH handles.
        if unsafe { collect(self.query) } != 0 {
            self.primed = false;
            return (0.0, 0.0, Vec::new());
        }
        if !self.primed {
            self.primed = true;
            return (0.0, 0.0, Vec::new());
        }

        let idle_vals = self.read_counter_values(self.idle_counter);
        let read_vals = self.read_counter_values(self.read_counter);
        let write_vals = self.read_counter_values(self.write_counter);
        let queue_vals = self.read_counter_values(self.queue_counter);
        let latency_vals = self.read_counter_values(self.latency_counter);
        let (mean, max, mut disks) = merge_disk_samples_full(
            &idle_vals,
            &read_vals,
            &write_vals,
            &queue_vals,
            &latency_vals,
        );
        enrich_disks_with_catalog(&mut disks, catalog);
        (mean, max, disks)
    }
}

/// Parses drive letters embedded in a PDH instance name (e.g. `"0 C: D:"` -> C and D bits).
pub(crate) fn parse_drive_letters_from_instance(instance: &str) -> u32 {
    let mut mask = 0u32;
    for token in instance.split_whitespace() {
        let bytes = token.as_bytes();
        if bytes.len() == 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
            mask |= drive_letter_bit(bytes[0] as char);
        }
    }
    mask
}

/// Attaches `device_number` and resolved `drive_letters` from `catalog` (falling back to any
/// drive letters already present in the PDH instance string).
pub(crate) fn enrich_disks_with_catalog(disks: &mut [DiskSample], catalog: Option<&DiskCatalog>) {
    for disk in disks {
        let dev_num = parse_disk_instance_number(&disk.instance);
        disk.device_number = dev_num;
        let from_pdh = parse_drive_letters_from_instance(&disk.instance);
        let from_cat = dev_num
            .and_then(|n| catalog.map(|c| c.drive_letters_for(n)))
            .unwrap_or(0);
        disk.drive_letters = from_cat | from_pdh;
    }
}

#[cfg(test)]
pub(crate) fn merge_disk_samples(
    idle_vals: &[(String, f64)],
    read_vals: &[(String, f64)],
    write_vals: &[(String, f64)],
) -> (f32, f32, Vec<DiskSample>) {
    merge_disk_samples_full(idle_vals, read_vals, write_vals, &[], &[])
}

pub(crate) fn merge_disk_samples_full(
    idle_vals: &[(String, f64)],
    read_vals: &[(String, f64)],
    write_vals: &[(String, f64)],
    queue_vals: &[(String, f64)],
    latency_vals: &[(String, f64)],
) -> (f32, f32, Vec<DiskSample>) {
    let mut by_instance: BTreeMap<String, DiskSample> = BTreeMap::new();
    let mut active_sum = 0.0_f64;
    let mut active_count = 0usize;
    let mut max_active = 0.0_f32;

    for (name, idle_pct) in idle_vals {
        if name.eq_ignore_ascii_case("_Total") {
            continue;
        }
        let Some(active) = valid_active_percent_from_idle(*idle_pct) else {
            continue;
        };
        active_sum += active as f64;
        active_count += 1;
        max_active = max_active.max(active);
        by_instance
            .entry(name.clone())
            .or_insert_with(|| DiskSample {
                instance: name.clone(),
                device_number: parse_disk_instance_number(name),
                drive_letters: parse_drive_letters_from_instance(name),
                ..Default::default()
            })
            .active_percent = active;
    }
    for (name, bps) in read_vals {
        if name.eq_ignore_ascii_case("_Total") {
            continue;
        }
        let val = if bps.is_finite() && *bps > 0.0 {
            *bps as u64
        } else {
            0
        };
        by_instance
            .entry(name.clone())
            .or_insert_with(|| DiskSample {
                instance: name.clone(),
                device_number: parse_disk_instance_number(name),
                drive_letters: parse_drive_letters_from_instance(name),
                ..Default::default()
            })
            .read_bytes_per_sec = val;
    }
    for (name, bps) in write_vals {
        if name.eq_ignore_ascii_case("_Total") {
            continue;
        }
        let val = if bps.is_finite() && *bps > 0.0 {
            *bps as u64
        } else {
            0
        };
        by_instance
            .entry(name.clone())
            .or_insert_with(|| DiskSample {
                instance: name.clone(),
                device_number: parse_disk_instance_number(name),
                drive_letters: parse_drive_letters_from_instance(name),
                ..Default::default()
            })
            .write_bytes_per_sec = val;
    }
    for (name, qlen) in queue_vals {
        if name.eq_ignore_ascii_case("_Total") {
            continue;
        }
        if qlen.is_finite() && *qlen >= 0.0 {
            by_instance
                .entry(name.clone())
                .or_insert_with(|| DiskSample {
                    instance: name.clone(),
                    device_number: parse_disk_instance_number(name),
                    drive_letters: parse_drive_letters_from_instance(name),
                    ..Default::default()
                })
                .queue_length = Some(*qlen);
        }
    }
    for (name, secs) in latency_vals {
        if name.eq_ignore_ascii_case("_Total") {
            continue;
        }
        if secs.is_finite() && *secs >= 0.0 {
            by_instance
                .entry(name.clone())
                .or_insert_with(|| DiskSample {
                    instance: name.clone(),
                    device_number: parse_disk_instance_number(name),
                    drive_letters: parse_drive_letters_from_instance(name),
                    ..Default::default()
                })
                .avg_latency_ms = Some(*secs * 1000.0);
        }
    }

    for disk in by_instance.values_mut() {
        disk.active_available = idle_vals
            .iter()
            .any(|(n, v)| n == &disk.instance && valid_active_percent_from_idle(*v).is_some());
        disk.throughput_available = [read_vals, write_vals].iter().all(|values| {
            values
                .iter()
                .any(|(n, v)| n == &disk.instance && v.is_finite() && *v >= 0.0)
        });
    }

    let mut disks: Vec<DiskSample> = by_instance.into_values().collect();
    disks.sort_by(|a, b| match (a.device_number, b.device_number) {
        (Some(na), Some(nb)) => na.cmp(&nb).then_with(|| a.instance.cmp(&b.instance)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.instance.cmp(&b.instance),
    });

    let mean_active = if active_count > 0 {
        (active_sum / active_count as f64).clamp(0.0, 100.0) as f32
    } else {
        0.0
    };
    (mean_active, max_active, disks)
}

fn read_pdh_item_name(ptr: *const u16, buf_start: usize, buf_end: usize) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let addr = ptr as usize;
    if addr < buf_start || addr >= buf_end {
        return String::new();
    }
    let max_units = (buf_end - addr) / size_of::<u16>();
    // SAFETY: ptr lies within array_buf and max_units does not exceed remaining buffer bounds.
    let slice = unsafe { std::slice::from_raw_parts(ptr, max_units) };
    crate::decode_utf16_nul(slice)
}

impl Drop for DiskCollector {
    fn drop(&mut self) {
        if !self.query.is_null()
            && let Some(close) = self.close_fn
        {
            // SAFETY: query is an open PDH handle owned by DiskCollector.
            let _ = unsafe { close(self.query) };
        }
        if !self.pdh_lib.is_invalid() && !self.pdh_lib.0.is_null() {
            // SAFETY: pdh_lib was loaded via LoadLibraryW and owned by DiskCollector.
            let _ = unsafe { FreeLibrary(self.pdh_lib) };
        }
    }
}

/// Returns true for `PDH_CSTATUS_VALID_DATA` (0) and `PDH_CSTATUS_NEW_DATA` (1).
pub(crate) const fn is_valid_pdh_status(status: u32) -> bool {
    status == 0 || status == 1
}

#[cfg(test)]
fn accumulate_disk_active(max_active: &mut f32, name: &str, idle_percent: f64) {
    if !name.eq_ignore_ascii_case("_Total") {
        *max_active = (*max_active).max(active_percent_from_idle(idle_percent));
    }
}

#[cfg(test)]
fn accumulate_disk_bytes(total: &mut f64, name: &str, bytes_per_sec: f64) {
    if !name.eq_ignore_ascii_case("_Total") && bytes_per_sec.is_finite() && bytes_per_sec > 0.0 {
        *total += bytes_per_sec;
    }
}

/// Aggregates physical disk active time across instances, excluding `_Total`.
#[cfg(test)]
pub(crate) fn aggregate_physical_disk_active_percent<S: AsRef<str>>(
    instances: impl IntoIterator<Item = (S, f64)>,
) -> f32 {
    let mut max_active = 0.0_f32;
    for (name, idle_percent) in instances {
        accumulate_disk_active(&mut max_active, name.as_ref(), idle_percent);
    }
    max_active
}

/// Aggregates physical disk read or write throughput (bytes/sec) across instances, excluding `_Total`.
#[cfg(test)]
pub(crate) fn aggregate_physical_disk_bytes_per_sec<S: AsRef<str>>(
    instances: impl IntoIterator<Item = (S, f64)>,
) -> u64 {
    let mut total = 0.0_f64;
    for (name, bytes_per_sec) in instances {
        accumulate_disk_bytes(&mut total, name.as_ref(), bytes_per_sec);
    }
    total.round().clamp(0.0, u64::MAX as f64) as u64
}

/// Validates `% Idle Time` within `[-0.5, 100.5]` and converts it to Task Manager-equivalent
/// active time (`0.0..=100.0`). Values outside `[-0.5, 100.5]` or non-finite values are rejected.
pub(crate) fn valid_active_percent_from_idle(idle_percent: f64) -> Option<f32> {
    if !idle_percent.is_finite() || !(-0.5..=100.5).contains(&idle_percent) {
        return None;
    }
    Some((100.0 - idle_percent).clamp(0.0, 100.0) as f32)
}

/// Converts `% Idle Time` to Task Manager-equivalent active time (`0.0..=100.0`), returning `0.0`
/// for rejected out-of-range or non-finite inputs.
#[cfg(test)]
pub(crate) fn active_percent_from_idle(idle_percent: f64) -> f32 {
    valid_active_percent_from_idle(idle_percent).unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::disk_info::{DiskDetails, DiskFeatures, DiskId, StorageBus};

    #[test]
    fn failed_collection_requires_a_new_warmup_sample() {
        unsafe extern "system" fn fail(_: *mut c_void) -> u32 {
            1
        }
        unsafe extern "system" fn succeed(_: *mut c_void) -> u32 {
            0
        }
        let handle = std::ptr::dangling_mut::<c_void>();
        let mut disk = DiskCollector {
            pdh_lib: HMODULE::default(),
            query: handle,
            idle_counter: handle,
            read_counter: handle,
            write_counter: handle,
            queue_counter: std::ptr::null_mut(),
            latency_counter: std::ptr::null_mut(),
            collect_fn: Some(fail),
            get_array_fn: None,
            close_fn: None,
            array_buf: Vec::new(),
            primed: true,
            last_init_attempt: Some(Instant::now()),
        };
        assert!(disk.sample_disks(None).2.is_empty());
        assert!(!disk.primed);
        disk.collect_fn = Some(succeed);
        assert!(disk.sample_disks(None).2.is_empty());
        assert!(disk.primed);
        disk.collect_fn = None;
        assert!(disk.sample_disks(None).2.is_empty());
    }

    #[test]
    fn merges_and_sorts_disks_numerically_excluding_total() {
        let idle = vec![
            ("_Total".to_owned(), 50.0),
            ("10 F:".to_owned(), 90.0),
            ("2 E:".to_owned(), 80.0),
            ("0 C:".to_owned(), 70.0),
        ];
        let reads = vec![
            ("10 F:".to_owned(), 100.0),
            ("2 E:".to_owned(), 200.0),
            ("0 C:".to_owned(), 300.0),
        ];
        let writes = vec![
            ("10 F:".to_owned(), 10.0),
            ("2 E:".to_owned(), 20.0),
            ("0 C:".to_owned(), 30.0),
        ];
        let queues = vec![("0 C:".to_owned(), 1.5), ("2 E:".to_owned(), 0.2)];
        let latency = vec![("0 C:".to_owned(), 0.0025)];

        let (_, _, disks) = merge_disk_samples_full(&idle, &reads, &writes, &queues, &latency);
        let instances: Vec<&str> = disks.iter().map(|d| d.instance.as_str()).collect();
        assert_eq!(instances, vec!["0 C:", "2 E:", "10 F:"]);
        assert_eq!(disks[0].queue_length, Some(1.5));
        assert_eq!(disks[0].avg_latency_ms, Some(2.5));
        assert_eq!(disks[2].queue_length, None);
        assert_eq!(disks[2].avg_latency_ms, None);
    }

    #[test]
    fn enriches_drive_letters_from_catalog_when_pdh_omits_them() {
        let catalog = DiskCatalog {
            disks: Arc::from([DiskDetails {
                id: DiskId(1),
                device_number: 0,
                drive_letters: drive_letter_bit('C') | drive_letter_bit('D'),
                model: Arc::from("VirtIO"),
                bus: StorageBus::Scsi,
                is_virtio: true,
                transfer_mode: None,
                standard: None,
                features: DiskFeatures::default(),
                capacity_bytes: None,
            }]),
        };
        let mut disks = vec![DiskSample {
            instance: "0".to_owned(),
            ..Default::default()
        }];
        enrich_disks_with_catalog(&mut disks, Some(&catalog));
        assert_eq!(disks[0].device_number, Some(0));
        assert_eq!(
            disks[0].drive_letters,
            drive_letter_bit('C') | drive_letter_bit('D')
        );
    }

    #[test]
    fn missing_optional_queue_and_latency_counters_do_not_rebuild_query() {
        unsafe extern "system" fn collect(_: *mut c_void) -> u32 {
            0
        }
        let handle = std::ptr::dangling_mut::<c_void>();
        let past = Instant::now() - PDH_REINIT_BACKOFF - Duration::from_secs(1);
        let mut collector = DiskCollector {
            pdh_lib: HMODULE::default(),
            query: handle,
            idle_counter: handle,
            read_counter: handle,
            write_counter: handle,
            queue_counter: std::ptr::null_mut(),
            latency_counter: std::ptr::null_mut(),
            collect_fn: Some(collect),
            get_array_fn: None,
            close_fn: None,
            primed: true,
            array_buf: Vec::new(),
            last_init_attempt: Some(past),
        };
        let _ = collector.sample_disks(None);
        assert_eq!(
            collector.last_init_attempt,
            Some(past),
            "missing optional queue/latency counters must not trigger full PDH query rebuild"
        );
    }
}
