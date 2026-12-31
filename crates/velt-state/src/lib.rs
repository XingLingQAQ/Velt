//! Pure-Rust state management for Velt: lock-free/minimal-lock snapshot store,
//! fixed-capacity history rings, Normal-mode app aggregation, and Pro-mode PPID trees.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Arc, RwLock, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub mod anomaly;
pub mod csv;
pub use anomaly::{
    Anomaly, AnomalyDetector, AnomalyEvent, AnomalyKind, AnomalyPhase, AnomalyTransition,
};
pub mod leak;
pub mod watch;
pub use csv::{
    ProcessCsvColumns, UTF8_BOM, export_ports_csv, export_processes_csv, export_services_csv,
    export_startup_csv, format_port_row_detail, format_process_row_detail,
    format_service_row_detail, format_startup_row_detail, write_csv_field,
};
pub use leak::{LeakAlert, LeakDetector, LeakKind};
pub use watch::{
    ANOMALY_CPU_THRESHOLD, ANOMALY_MEM_THRESHOLD, ANOMALY_MIN_SAMPLES,
    AnomalyEvent as HistoryAnomalyEvent, AnomalyKind as HistoryAnomalyKind, DAY_SECS, HEATMAP_DAYS,
    HOURS_PER_DAY, HeatmapCell, HourlyHeatmap30d, MAX_RUNS_PER_PROGRAM, MAX_SAMPLES_PER_RUN,
    MAX_WATCHED_PROGRAMS, ProcessWatchRun, ProcessWatchSample, ProcessWatchStore,
    ProcessWatchWriter, RunStats, WATCH_RETENTION_SECS, WatchLimitReached, WatchedProgram,
    build_30d_heatmap, detect_anomalies,
};

use velt_core::{
    CoreError, DiskSample, GpuAdapterSample, ListeningPort, NetworkAdapterSample, NpuAdapterSample,
    PortProtocol, ProcessCategory, ProcessGroup, ProcessIoSource, ProcessKey, ProcessSample,
    ServiceInfo, SessionState, SystemCollector, SystemSnapshot, SystemSummary, UserSession,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Normal,
    Pro,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessFilter {
    All,
    App,
    Background,
    System,
    HighUsage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    Name,
    Pid,
    Status,
    Cpu,
    Gpu,
    Memory,
    Disk,
    Net,
    Threads,
    Port,
    User,
    Arch,
    Description,
}

impl SortColumn {
    /// Default sort direction on first click, matching Windows Task Manager
    /// (ascending for text columns, descending for numeric/metric columns).
    pub const fn default_asc(self) -> bool {
        match self {
            Self::Name | Self::Status | Self::User | Self::Arch | Self::Description => true,
            Self::Pid
            | Self::Cpu
            | Self::Gpu
            | Self::Memory
            | Self::Disk
            | Self::Net
            | Self::Threads
            | Self::Port => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawerTab {
    Overview,
    Scheduling,
    Modules,
    ThreadsHandles,
    Privileges,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleState {
    Normal,
    New,
    Exited,
}

#[derive(Debug, Clone)]
pub struct ProcessRow {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub desc: Arc<str>,
    pub window_title: String,
    pub subprocess_role: Option<velt_core::SubprocessRole>,
    pub semantic_tag: velt_core::SemanticTag,
    pub exe_path: Arc<str>,
    pub user: Arc<str>,
    pub session_id: u32,
    pub arch: String,
    pub integrity: String,
    pub group: ProcessGroup,
    pub child_count: u32,
    pub depth: u16,
    pub cpu_percent: f32,
    pub kernel_percent: f32,
    pub user_percent: f32,
    pub memory_bytes: u64,
    pub commit_bytes: u64,
    pub disk_bytes_per_sec: u64,
    pub io_source: ProcessIoSource,
    /// No comparable process I/O samples contributed to this row.
    pub io_pending: bool,
    pub net_bps: u64,
    pub net_source: velt_core::ProcessNetSource,
    pub net_status: velt_core::RateStatus,
    pub gpu_status: velt_core::RateStatus,
    pub read_total_bytes: u64,
    pub write_total_bytes: u64,
    pub threads: u32,
    pub handles: u32,
    pub is_suspended: bool,
    pub is_efficiency_mode: bool,
    pub is_hung: bool,
    pub has_visible_window: bool,
    pub category: ProcessCategory,
    pub primary_port: Option<u16>,
    pub create_time: i64,
    pub gpu_percent: f32,
    pub context_switches: u64,
    pub hard_faults: u32,
    pub paged_pool_bytes: u64,
    pub non_paged_pool_bytes: u64,
    pub gpu_dedicated_bytes: u64,
    pub gpu_shared_bytes: u64,
    pub command_line: Arc<str>,
    pub file_version: Arc<str>,
    pub webview_host_name: Arc<str>,
    pub webview_host_exe_path: Arc<str>,
    pub all_members_pending: bool,
}

impl ProcessRow {
    fn empty_header() -> Self {
        Self {
            pid: 0,
            ppid: 0,
            name: String::new(),
            desc: Arc::from(""),
            window_title: String::new(),
            subprocess_role: None,
            semantic_tag: velt_core::SemanticTag::None,
            exe_path: Arc::from(""),
            user: Arc::from(""),
            session_id: 0,
            arch: String::new(),
            integrity: String::new(),
            group: ProcessGroup::System,
            child_count: 0,
            depth: 0,
            cpu_percent: 0.0,
            kernel_percent: 0.0,
            user_percent: 0.0,
            memory_bytes: 0,
            commit_bytes: 0,
            disk_bytes_per_sec: 0,
            io_source: ProcessIoSource::Unknown,
            io_pending: false,
            net_bps: 0,
            net_source: Default::default(),
            net_status: Default::default(),
            gpu_status: Default::default(),
            read_total_bytes: 0,
            write_total_bytes: 0,
            threads: 0,
            handles: 0,
            is_suspended: false,
            is_efficiency_mode: false,
            is_hung: false,
            has_visible_window: false,
            category: ProcessCategory::Windows,
            primary_port: None,
            create_time: 0,
            gpu_percent: 0.0,
            context_switches: 0,
            hard_faults: 0,
            paged_pool_bytes: 0,
            non_paged_pool_bytes: 0,
            gpu_dedicated_bytes: 0,
            gpu_shared_bytes: 0,
            command_line: Arc::from(""),
            file_version: Arc::from(""),
            webview_host_name: Arc::from(""),
            webview_host_exe_path: Arc::from(""),
            all_members_pending: false,
        }
    }

    /// Canonical grouping key; splits attributed WebView2 processes by host app.
    pub fn group_key(&self) -> String {
        velt_core::process_group_key(&self.name, &self.webview_host_name)
    }

    /// Executable path for icon lookup; reuses host app icon for attributed WebView2.
    pub fn icon_exe_path(&self) -> &str {
        if !self.webview_host_exe_path.is_empty() {
            self.webview_host_exe_path.as_ref()
        } else {
            self.exe_path.as_ref()
        }
    }

    pub fn is_elevated(&self) -> bool {
        velt_core::i18n::is_elevated_integrity(&self.integrity)
    }

    /// Project live data using its snapshot's measurement scope and baseline.
    pub fn from_snapshot(process: &ProcessSample, summary: &SystemSummary) -> Self {
        let mut row = Self::from(process);
        row.io_source = summary.process_io_source;
        row.net_source = summary.process_net_source;
        row.net_status = summary.net_status_for(process.into());
        row.gpu_status = summary.gpu_status_for(process);
        if !row.gpu_status.measured() {
            row.gpu_percent = 0.0;
        }
        if !row.net_status.measured() {
            row.net_bps = 0;
        }
        row.io_pending = summary.process_rates_pending(ProcessKey::from(process));
        if row.io_pending {
            row.disk_bytes_per_sec = 0;
        }
        row
    }

    /// Estimates power impact level (`0..=4`) from CPU, GPU, and disk activity.
    pub fn power_usage_level(&self) -> (&'static str, u8) {
        let s = &velt_core::i18n::strings().state;
        let disk_mb = if self.io_source == ProcessIoSource::PhysicalDisk && !self.io_pending {
            self.disk_bytes_per_sec as f32 / (1024.0 * 1024.0)
        } else {
            0.0
        };
        let score = self.cpu_percent + self.gpu_percent * 0.5 + disk_mb * 0.5;
        if score >= 35.0 {
            (s.power_very_high, 4)
        } else if score >= 15.0 {
            (s.power_high, 3)
        } else if score >= 4.0 {
            (s.power_medium, 2)
        } else if score >= 0.5 {
            (s.power_low, 1)
        } else {
            (s.power_very_low, 0)
        }
    }

    pub fn display_name(&self) -> (&str, Option<&str>) {
        let primary = if self.child_count > 1 {
            self.group_display_name()
        } else if !self.window_title.is_empty() {
            self.window_title.as_str()
        } else if let Some(role) = self.subprocess_role {
            role.label()
        } else if !self.desc.is_empty() {
            self.desc.as_ref()
        } else {
            self.name.as_str()
        };
        let secondary = (!primary.eq_ignore_ascii_case(&self.name)).then_some(self.name.as_str());
        (primary, secondary)
    }

    /// Group summaries describe the executable, not the representative child's role.
    pub fn group_display_name(&self) -> &str {
        if !self.webview_host_name.is_empty() {
            &self.webview_host_name
        } else if !self.desc.is_empty() {
            &self.desc
        } else {
            &self.name
        }
    }

    pub fn is_webview_attributed(&self, is_group_child: bool) -> bool {
        !self.webview_host_name.is_empty() && !(is_group_child && self.subprocess_role.is_some())
    }

    pub fn visible_sort_name(&self, is_group_child: bool) -> &str {
        if self.is_webview_attributed(is_group_child) {
            self.webview_host_name.as_ref()
        } else {
            self.display_name().0
        }
    }

    pub fn status_label(&self) -> Option<&'static str> {
        let s = &velt_core::i18n::strings().state;
        if self.is_hung {
            Some(s.status_hung)
        } else if self.is_suspended {
            Some(s.status_suspended)
        } else if self.is_efficiency_mode {
            Some(s.status_efficiency_mode)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CategoryHeader {
    pub category: ProcessCategory,
    pub count: usize,
    pub collapsed: bool,
}

#[derive(Debug, Clone)]
pub struct ProcessListItem {
    pub row: ProcessRow,
    pub category_header: Option<CategoryHeader>,
    pub is_group_child: bool,
    pub has_children: bool,
    pub is_expanded: bool,
    pub lifecycle: LifecycleState,
}

impl ProcessListItem {
    /// Expanded normal groups are summaries. Their representative already has
    /// a child row; selecting both with one key would trap arrow navigation.
    pub fn focus_key(&self, mode: ViewMode) -> Option<(u32, i64)> {
        if self.category_header.is_some()
            || self.lifecycle == LifecycleState::Exited
            || (mode == ViewMode::Normal && self.has_children && self.is_expanded)
        {
            return None;
        }
        Some((self.row.pid, self.row.create_time))
    }
}

#[derive(Debug, Clone)]
pub struct UserSessionRow {
    pub session_id: u32,
    pub username: String,
    pub domain: String,
    pub session_name: String,
    pub state: SessionState,
    pub cpu_percent: f32,
    pub memory_bytes: u64,
    pub disk_bytes_per_sec: u64,
    pub net_bytes_per_sec: u64,
    pub net_status: velt_core::RateStatus,
    pub gpu_status: velt_core::RateStatus,
    pub gpu_percent: f32,
    pub process_count: u32,
    /// No process in this nonempty session has a comparable rate sample yet.
    pub all_rates_pending: bool,
}

impl From<&ProcessSample> for ProcessRow {
    fn from(process: &ProcessSample) -> Self {
        Self {
            pid: process.pid,
            ppid: process.ppid,
            name: process.name.clone(),
            desc: process.file_description.clone(),
            window_title: process.window_title.clone(),
            subprocess_role: process.subprocess_role,
            semantic_tag: process.semantic_tag.clone(),
            exe_path: process.exe_path.clone(),
            user: process.user.clone(),
            session_id: process.session_id,
            arch: process.arch.clone(),
            integrity: process.integrity.clone(),
            group: process.group,
            child_count: 1,
            depth: 0,
            cpu_percent: process.cpu_percent,
            kernel_percent: process.kernel_percent,
            user_percent: process.user_percent,
            memory_bytes: process.private_working_set,
            commit_bytes: process.commit_bytes,
            disk_bytes_per_sec: process.disk_bytes_per_sec,
            io_source: ProcessIoSource::Unknown,
            io_pending: false,
            net_bps: process.net_bps,
            net_source: Default::default(),
            net_status: Default::default(),
            gpu_status: Default::default(),
            read_total_bytes: process.read_total_bytes,
            write_total_bytes: process.write_total_bytes,
            threads: process.threads,
            handles: process.handles,
            is_suspended: process.is_suspended,
            is_efficiency_mode: process.is_efficiency_mode,
            is_hung: process.is_hung,
            has_visible_window: process.has_visible_window,
            category: process.category,
            primary_port: None,
            create_time: process.create_time,
            gpu_percent: process.gpu_percent,
            context_switches: process.context_switches,
            hard_faults: process.hard_faults,
            paged_pool_bytes: process.paged_pool_bytes,
            non_paged_pool_bytes: process.non_paged_pool_bytes,
            gpu_dedicated_bytes: process.gpu_dedicated_bytes,
            gpu_shared_bytes: process.gpu_shared_bytes,
            command_line: process.command_line.clone(),
            file_version: process.file_version.clone(),
            webview_host_name: process.webview_host_name.clone(),
            webview_host_exe_path: process.webview_host_exe_path.clone(),
            all_members_pending: false,
        }
    }
}

/// Fixed-capacity chronological ring buffer backed by stack storage.
pub struct RingBuffer<const N: usize> {
    values: [f32; N],
    next: usize,
    len: usize,
    last_ms: Option<u64>,
    bucket_weight_ms: u64,
}

impl<const N: usize> Default for RingBuffer<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> RingBuffer<N> {
    pub fn new() -> Self {
        Self {
            values: [0.0; N],
            last_ms: None,
            next: 0,
            len: 0,
            bucket_weight_ms: 0,
        }
    }

    #[inline(never)]
    pub fn push(&mut self, value: f32) {
        if N == 0 {
            return;
        }
        self.values[self.next] = value;
        self.next = (self.next + 1) % N;
        self.len = (self.len + 1).min(N);
    }

    // Only break existing lines. Warming up an absent device must not manufacture a history.
    fn gap_at(&mut self, now_ms: u64) {
        if !self.is_empty() {
            self.push_at(now_ms, f32::NAN, false);
        }
    }

    /// One slot per elapsed second. Same-second readings are duration-weighted
    /// averaged, normal two-second cadence uses an interpolated segment (or the
    /// measured interval average for rate counters). Real gaps have no measured value.
    fn push_at(&mut self, now_ms: u64, value: f32, interval_rate: bool) {
        let last = self.last_ms.replace(now_ms);
        if N == 0 {
            return;
        }
        let Some(last) = last.filter(|last| *last <= now_ms) else {
            self.len = 0;
            self.next = 0;
            self.bucket_weight_ms = 0;
            self.push(value);
            return;
        };
        if now_ms == last && !self.is_empty() {
            return;
        }
        let steps = (now_ms / 1000 - last / 1000).min(N as u64);
        let dt_ms = now_ms.saturating_sub(last).clamp(1, 1000);
        if steps == 0 && !self.is_empty() {
            let idx = (self.next + N - 1) % N;
            let prev = self.values[idx];
            if prev.is_finite() && value.is_finite() {
                let prev_w = if self.bucket_weight_ms == 0 {
                    dt_ms
                } else {
                    self.bucket_weight_ms
                };
                let total_w = prev_w.saturating_add(dt_ms);
                let blended =
                    (prev as f64 * prev_w as f64 + value as f64 * dt_ms as f64) / total_w as f64;
                self.values[idx] = blended as f32;
                self.bucket_weight_ms = total_w;
            } else {
                self.values[idx] = value;
                self.bucket_weight_ms = dt_ms;
            }
            return;
        }
        let previous = self.latest();
        for i in 1..steps {
            let slot = if now_ms - last > 2500 || !previous.is_finite() {
                f32::NAN
            } else if interval_rate {
                value
            } else {
                previous + (value - previous) * (i as f32 / steps as f32)
            };
            self.push(slot);
        }
        self.bucket_weight_ms = dt_ms;
        self.push(value);
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn latest(&self) -> f32 {
        if self.is_empty() {
            0.0
        } else {
            self.values[if self.next == 0 { N - 1 } else { self.next - 1 }]
        }
    }

    #[inline(never)]
    pub fn copy_values<'a>(&self, output: &'a mut [f32; N]) -> &'a [f32] {
        let start = if self.len == N { self.next } else { 0 };
        let tail_len = self.len.min(N - start);
        let (tail, head) = output[..self.len].split_at_mut(tail_len);
        tail.copy_from_slice(&self.values[start..start + tail_len]);
        head.copy_from_slice(&self.values[..self.len - tail_len]);
        &output[..self.len]
    }

    pub fn to_vec(&self) -> Vec<f32> {
        if self.len < N {
            self.values[..self.len].to_vec()
        } else {
            self.values[self.next..]
                .iter()
                .chain(&self.values[..self.next])
                .copied()
                .collect()
        }
    }
}

/// Sixty one-second RX/TX buckets in MB/s. Faster samples update the current bucket;
/// slower samples fill their elapsed interval with the measured average rate.
#[derive(Default)]
pub struct NetworkHistory {
    pub rx: RingBuffer<60>,
    pub tx: RingBuffer<60>,
}

impl NetworkHistory {
    fn gap_at(&mut self, now_ms: u64) {
        self.rx.gap_at(now_ms);
        self.tx.gap_at(now_ms);
    }

    /// Both directions have one sample per bucket. A missing direction leaves a gap.
    pub fn copy_total<'a>(&self, out: &'a mut [f32; 60]) -> &'a [f32] {
        let len = self.rx.copy_values(out).len();
        let mut scratch = [0.0; 60];
        let tx = self.tx.copy_values(&mut scratch);
        if len != tx.len() {
            return &[];
        }
        for (value, send) in out.iter_mut().zip(tx) {
            *value += send;
        }
        &out[..len]
    }
    fn push(&mut self, timestamp_ms: u64, rx: u64, tx: u64) {
        let rx = rx as f32 / (1024.0 * 1024.0);
        let tx = tx as f32 / (1024.0 * 1024.0);
        self.rx.push_at(timestamp_ms, rx, true);
        self.tx.push_at(timestamp_ms, tx, true);
    }
}

/// Sixty one-second per-engine and VRAM percentage histories for one GPU adapter.
#[derive(Default)]
pub struct GpuEngineHistories {
    pub engine_3d: RingBuffer<60>,
    pub engine_copy: RingBuffer<60>,
    pub engine_video_decode: RingBuffer<60>,
    pub engine_video_encode: RingBuffer<60>,
    pub dedicated_vram_pct: RingBuffer<60>,
    pub shared_vram_pct: RingBuffer<60>,
}

impl GpuEngineHistories {
    fn gap_at(&mut self, now_ms: u64) {
        self.engine_3d.gap_at(now_ms);
        self.engine_copy.gap_at(now_ms);
        self.engine_video_decode.gap_at(now_ms);
        self.engine_video_encode.gap_at(now_ms);
        self.dedicated_vram_pct.gap_at(now_ms);
        self.shared_vram_pct.gap_at(now_ms);
    }

    fn push(&mut self, timestamp_ms: u64, gpu: &GpuAdapterSample) {
        self.engine_3d.push_at(timestamp_ms, gpu.engine_3d, false);
        self.engine_copy
            .push_at(timestamp_ms, gpu.engine_copy, false);
        self.engine_video_decode
            .push_at(timestamp_ms, gpu.engine_video_decode, false);
        self.engine_video_encode
            .push_at(timestamp_ms, gpu.engine_video_encode, false);
        let ded_pct = if gpu.vram_total_bytes > 0 {
            ((gpu.vram_used_bytes as f64 / gpu.vram_total_bytes as f64) * 100.0).clamp(0.0, 100.0)
                as f32
        } else {
            0.0
        };
        let shared_pct = if gpu.shared_vram_total_bytes > 0 {
            ((gpu.shared_vram_used_bytes as f64 / gpu.shared_vram_total_bytes as f64) * 100.0)
                .clamp(0.0, 100.0) as f32
        } else {
            0.0
        };
        self.dedicated_vram_pct
            .push_at(timestamp_ms, ded_pct, false);
        self.shared_vram_pct
            .push_at(timestamp_ms, shared_pct, false);
    }
}

/// One atomic mailbox: a failed tick must supersede an unread success, and vice versa.
#[derive(Clone, Default)]
pub struct SharedSnapshot {
    slot: Arc<RwLock<Option<CollectorEvent>>>,
}

#[derive(Clone)]
pub enum CollectorEvent {
    Snapshot(Arc<SystemSnapshot>),
    Failed(Arc<str>),
}
impl SharedSnapshot {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn publish(&self, snapshot: SystemSnapshot) {
        self.publish_result(Ok(snapshot));
    }
    pub fn publish_result(&self, result: Result<SystemSnapshot, CoreError>) {
        let event = match result {
            Ok(snapshot) => CollectorEvent::Snapshot(Arc::new(snapshot)),
            Err(e) => CollectorEvent::Failed(e.to_string().into()),
        };
        let previous = self
            .slot
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .replace(event);
        drop(previous);
    }
    pub fn load(&self) -> Option<Arc<SystemSnapshot>> {
        match self
            .slot
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()?
        {
            CollectorEvent::Snapshot(snapshot) => Some(snapshot.clone()),
            CollectorEvent::Failed(_) => None,
        }
    }
    pub fn take_event(&self) -> Option<CollectorEvent> {
        self.slot.write().unwrap_or_else(|e| e.into_inner()).take()
    }
    pub fn take(&self) -> Option<Arc<SystemSnapshot>> {
        match self.take_event()? {
            CollectorEvent::Snapshot(snapshot) => Some(snapshot),
            CollectorEvent::Failed(_) => None,
        }
    }
}

enum CollectorCommand {
    Stop,
    Ports(bool),
    SetInterval(u64),
    SetNetAdapter(Option<u64>),
    SetCpuUseUtility(bool),
    SetExtraColsMask(u32),
    Refresh,
}

/// Background telemetry sampling thread with on-demand wakeups and port-collection gating.
pub struct CollectorLoop {
    command_sender: mpsc::Sender<CollectorCommand>,
    stopping: Arc<AtomicBool>,
    collect_ports: bool,
    thread: Option<JoinHandle<()>>,
}

impl CollectorLoop {
    pub fn start(
        shared: SharedSnapshot,
        interval_ms: u64,
        on_update: Box<dyn Fn() + Send + 'static>,
    ) -> Result<Self, CoreError> {
        Self::start_with_ports(shared, interval_ms, true, on_update)
    }

    pub fn start_with_ports(
        shared: SharedSnapshot,
        interval_ms: u64,
        mut collect_ports: bool,
        on_update: Box<dyn Fn() + Send + 'static>,
    ) -> Result<Self, CoreError> {
        let (command_sender, command_receiver) = mpsc::channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stopping);
        let mut interval = Duration::from_millis(interval_ms.max(100));
        let thread = thread::Builder::new()
            .name("velt-collector".to_owned())
            .spawn(Box::new(move || {
                if stop_flag.load(AtomicOrdering::Acquire) {
                    return;
                }
                let mut collector = match SystemCollector::new_fast() {
                    Ok(collector) => collector,
                    Err(error) => {
                        shared.publish_result(Err(error));
                        on_update();
                        return;
                    }
                };
                collector.set_stop_flag(Arc::clone(&stop_flag));
                let initial = collector.collect_fast_initial();
                if stop_flag.load(AtomicOrdering::Acquire) {
                    return;
                }
                shared.publish_result(initial);
                on_update();
                loop {
                    match command_receiver.try_recv() {
                        Ok(CollectorCommand::Stop) | Err(mpsc::TryRecvError::Disconnected) => {
                            return;
                        }
                        Ok(CollectorCommand::Ports(enabled)) => collect_ports = enabled,
                        Ok(CollectorCommand::SetInterval(ms)) => {
                            interval = Duration::from_millis(ms.max(100));
                        }
                        Ok(CollectorCommand::SetNetAdapter(luid)) => {
                            collector.set_net_adapter(luid);
                        }
                        Ok(CollectorCommand::SetCpuUseUtility(use_utility)) => {
                            collector.set_cpu_use_utility(use_utility);
                        }
                        Ok(CollectorCommand::SetExtraColsMask(mask)) => {
                            collector.set_extra_cols_mask(mask);
                        }
                        Ok(CollectorCommand::Refresh) => {}
                        Err(mpsc::TryRecvError::Empty) => break,
                    }
                }
                collector.init_telemetry();
                let mut periodic_deadline = std::time::Instant::now();
                loop {
                    loop {
                        match command_receiver.try_recv() {
                            Ok(CollectorCommand::Stop) | Err(mpsc::TryRecvError::Disconnected) => {
                                return;
                            }
                            Ok(CollectorCommand::Ports(enabled)) => collect_ports = enabled,
                            Ok(CollectorCommand::SetInterval(ms)) => {
                                interval = Duration::from_millis(ms.max(100));
                            }
                            Ok(CollectorCommand::SetNetAdapter(luid)) => {
                                collector.set_net_adapter(luid);
                            }
                            Ok(CollectorCommand::SetCpuUseUtility(use_utility)) => {
                                collector.set_cpu_use_utility(use_utility);
                            }
                            Ok(CollectorCommand::SetExtraColsMask(mask)) => {
                                collector.set_extra_cols_mask(mask);
                            }
                            Ok(CollectorCommand::Refresh) => {}
                            Err(mpsc::TryRecvError::Empty) => break,
                        }
                    }
                    let result = collector.collect_with_ports_batched(collect_ports, Some(64));
                    if stop_flag.load(AtomicOrdering::Acquire) {
                        return;
                    }
                    shared.publish_result(result);
                    on_update();
                    let sampled_at = std::time::Instant::now();
                    let last_sample_at = Some(sampled_at);
                    periodic_deadline =
                        advance_sample_deadline(periodic_deadline, sampled_at, interval);
                    let mut manual_refresh_at: Option<std::time::Instant> = None;

                    loop {
                        let now = std::time::Instant::now();
                        let next_sample_at =
                            effective_sample_deadline(periodic_deadline, manual_refresh_at);
                        if now >= next_sample_at {
                            break;
                        }
                        let wait = next_sample_at.saturating_duration_since(now);
                        match command_receiver.recv_timeout(wait) {
                            Ok(CollectorCommand::Ports(enabled)) => collect_ports = enabled,
                            Ok(CollectorCommand::SetInterval(ms)) => {
                                interval = Duration::from_millis(ms.max(100));
                                if let Some(last) = last_sample_at {
                                    (periodic_deadline, manual_refresh_at) =
                                        reschedule_interval(last, interval, manual_refresh_at);
                                }
                            }
                            Ok(CollectorCommand::SetNetAdapter(luid)) => {
                                collector.set_net_adapter(luid);
                            }
                            Ok(CollectorCommand::SetCpuUseUtility(use_utility)) => {
                                collector.set_cpu_use_utility(use_utility);
                            }
                            Ok(CollectorCommand::SetExtraColsMask(mask)) => {
                                collector.set_extra_cols_mask(mask);
                            }
                            Ok(CollectorCommand::Refresh) => {
                                let now = std::time::Instant::now();
                                let (updated_manual, sample_now) = schedule_manual_refresh(
                                    now,
                                    last_sample_at,
                                    periodic_deadline,
                                    interval,
                                );
                                if sample_now {
                                    break;
                                }
                                manual_refresh_at = Some(updated_manual);
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => break,
                            Ok(CollectorCommand::Stop)
                            | Err(mpsc::RecvTimeoutError::Disconnected) => {
                                return;
                            }
                        }
                    }
                }
            }) as Box<dyn FnOnce() + Send>)
            .map_err(|e| CoreError::Win32(e.raw_os_error().unwrap_or(8) as u32))?;
        Ok(Self {
            command_sender,
            stopping,
            collect_ports,
            thread: Some(thread),
        })
    }

    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }

    pub fn set_collect_ports(&mut self, enabled: bool) {
        if self.collect_ports != enabled {
            self.collect_ports = enabled;
            let _ = self.command_sender.send(CollectorCommand::Ports(enabled));
        }
    }

    pub fn set_interval_ms(&self, interval_ms: u64) {
        let _ = self
            .command_sender
            .send(CollectorCommand::SetInterval(interval_ms));
    }

    pub fn set_net_adapter(&self, luid: Option<u64>) {
        let _ = self
            .command_sender
            .send(CollectorCommand::SetNetAdapter(luid));
    }

    pub fn set_cpu_use_utility(&self, use_utility: bool) {
        let _ = self
            .command_sender
            .send(CollectorCommand::SetCpuUseUtility(use_utility));
    }

    pub fn set_extra_cols_mask(&self, mask: u32) {
        let _ = self
            .command_sender
            .send(CollectorCommand::SetExtraColsMask(mask));
    }

    pub fn refresh(&self) {
        let _ = self.command_sender.send(CollectorCommand::Refresh);
    }

    pub fn request_stop(&self) {
        if !self.stopping.swap(true, AtomicOrdering::AcqRel) {
            let _ = self.command_sender.send(CollectorCommand::Stop);
        }
    }

    /// False means there is still a native call outstanding, or the thread panicked.
    /// A timeout does not lose ownership: teardown can wait again off the UI thread.
    pub fn stop_with_timeout(&mut self, timeout: Duration) -> bool {
        self.request_stop();
        let Some(handle) = self.thread.as_ref() else {
            return true;
        };
        if !wait_for_worker(handle, timeout) {
            return false;
        }
        self.thread.take().is_none_or(|h| h.join().is_ok())
    }

    pub fn stop(&mut self) {
        if !self.stop_with_timeout(Duration::from_millis(150)) {
            eprintln!("Velt: telemetry shutdown still pending or worker failed");
        }
    }
}

pub(crate) fn min_sample_window(interval: Duration) -> Duration {
    let interval_ms = (interval.as_millis() as u64).max(100);
    let min_ms = (interval_ms / 2).clamp(150, 400).min(interval_ms);
    Duration::from_millis(min_ms)
}

pub(crate) fn advance_sample_deadline(
    prev_deadline: std::time::Instant,
    sampled_at: std::time::Instant,
    interval: Duration,
) -> std::time::Instant {
    let min_next = sampled_at + min_sample_window(interval);
    if sampled_at < prev_deadline {
        return prev_deadline.max(min_next);
    }
    let candidate = prev_deadline + interval;
    let next = if candidate > sampled_at {
        candidate
    } else {
        sampled_at + interval
    };
    next.max(min_next)
}

pub(crate) fn schedule_manual_refresh(
    now: std::time::Instant,
    last_sample_at: Option<std::time::Instant>,
    next_sample_at: std::time::Instant,
    interval: Duration,
) -> (std::time::Instant, bool) {
    let Some(last) = last_sample_at else {
        return (now, true);
    };
    let earliest = last + min_sample_window(interval);
    if now >= earliest {
        (now, true)
    } else {
        (next_sample_at.min(earliest), false)
    }
}

pub(crate) fn reschedule_interval(
    last_sample_at: std::time::Instant,
    interval: Duration,
    manual_refresh_at: Option<std::time::Instant>,
) -> (std::time::Instant, Option<std::time::Instant>) {
    let min_at = last_sample_at + min_sample_window(interval);
    let periodic = (last_sample_at + interval).max(min_at);
    let manual = manual_refresh_at.map(|_| min_at);
    (periodic, manual)
}

pub(crate) fn effective_sample_deadline(
    periodic_deadline: std::time::Instant,
    manual_refresh_at: Option<std::time::Instant>,
) -> std::time::Instant {
    manual_refresh_at.map_or(periodic_deadline, |m| periodic_deadline.min(m))
}

fn wait_for_worker(handle: &JoinHandle<()>, timeout: Duration) -> bool {
    if handle.thread().id() == thread::current().id() {
        return false;
    }
    let start = std::time::Instant::now();
    while !handle.is_finished() {
        let remaining = timeout.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return false;
        }
        thread::sleep(remaining.min(Duration::from_millis(2)));
    }
    true
}

impl Drop for CollectorLoop {
    fn drop(&mut self) {
        self.stop();
    }
}

/// UI-thread state store holding process rows, history rings, filters, sort order, and selection.
pub struct AppState {
    pub mode: ViewMode,
    pub tree_view: bool,
    pub collapsed_categories: [bool; 3],
    pub filter: ProcessFilter,
    pub sort: SortColumn,
    pub sort_asc: bool,
    pub search_query: String,
    pub paused: bool,
    pub ctrl_frozen: bool,
    pub selected_process: Option<(u32, i64)>,
    pub drawer_tab: DrawerTab,
    pub selected_gpu_luid: Option<u64>,
    pub selected_npu_luid: Option<u64>,
    pub selected_net_adapter: Option<u64>,
    pub selected_disk_instance: Option<String>,
    pub expanded_groups: HashSet<String>,
    pub collapsed_tree_pids: HashSet<(u32, i64)>,
    pub cpu_history: RingBuffer<60>,
    /// Tray and widgets track incoming readings even while the list is frozen.
    pub live_cpu_history: RingBuffer<16>,
    live_cpu_utility: Option<bool>,
    pub kernel_cpu_history: RingBuffer<60>,
    last_cpu_utility_mode: Option<bool>,
    /// One-second buckets in processor-group order; storage changes only with core count.
    pub per_core_cpu_history: Vec<RingBuffer<60>>,
    pub mem_history: RingBuffer<60>,
    pub disk_history: RingBuffer<60>,
    pub disk_active_history: RingBuffer<60>,
    pub net_history: RingBuffer<60>,
    pub net_histories: HashMap<u64, NetworkHistory>,
    pub net_all_history: NetworkHistory,
    pub gpu_history: RingBuffer<60>,
    pub gpu_histories: HashMap<u64, RingBuffer<60>>,
    pub gpu_detail_histories: HashMap<u64, GpuEngineHistories>,
    pub npu_history: RingBuffer<60>,
    pub npu_histories: HashMap<u64, RingBuffer<60>>,
    pub disk_histories: HashMap<String, RingBuffer<60>>,
    disk_device_instances: HashMap<u32, String>,
    pub new_pids: HashMap<(u32, i64), u64>,
    pub exited_rows: Vec<(ProcessRow, u64)>,
    initialized_lifecycle: bool,
    pub view_rev: u64,
    pub latest: Option<Arc<SystemSnapshot>>,
    deferred_snapshot: Option<Arc<SystemSnapshot>>,
    pub leak_detector: LeakDetector,
    pub leak_filter_only: bool,
    pub process_watch: ProcessWatchStore,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

fn wildcard_matches(text: &str, pattern: &str) -> bool {
    let text: Vec<char> = text.chars().collect();
    let pattern: Vec<char> = pattern.chars().collect();
    let (mut ti, mut pi) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut star_ti = 0usize;
    while ti < text.len() {
        if pi < pattern.len() && (pattern[pi] == '?' || pattern[pi] == text[ti]) {
            ti += 1;
            pi += 1;
        } else if pi < pattern.len() && pattern[pi] == '*' {
            star = Some(pi);
            pi += 1;
            star_ti = ti;
        } else if let Some(s) = star {
            pi = s + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < pattern.len() && pattern[pi] == '*' {
        pi += 1;
    }
    pi == pattern.len()
}

fn process_text_matches(text: &str, query: &str, glob: bool) -> bool {
    if text.is_empty() {
        return false;
    }
    let lower = velt_core::to_lowercase_unicode(text);
    if glob {
        wildcard_matches(&lower, query)
    } else {
        lower.contains(query)
    }
}

impl AppState {
    pub fn new() -> Self {
        Self {
            mode: ViewMode::Normal,
            tree_view: false,
            collapsed_categories: [false; 3],
            filter: ProcessFilter::All,
            sort: SortColumn::Memory,
            sort_asc: SortColumn::Memory.default_asc(),
            search_query: String::new(),
            paused: false,
            ctrl_frozen: false,
            selected_process: None,
            drawer_tab: DrawerTab::Overview,
            selected_gpu_luid: None,
            selected_npu_luid: None,
            selected_net_adapter: None,
            selected_disk_instance: None,
            expanded_groups: HashSet::new(),
            collapsed_tree_pids: HashSet::new(),
            cpu_history: RingBuffer::new(),
            live_cpu_history: RingBuffer::new(),
            live_cpu_utility: None,
            kernel_cpu_history: RingBuffer::new(),
            last_cpu_utility_mode: None,
            per_core_cpu_history: Vec::new(),
            mem_history: RingBuffer::new(),
            disk_history: RingBuffer::new(),
            disk_active_history: RingBuffer::new(),
            net_history: RingBuffer::new(),
            net_histories: HashMap::new(),
            net_all_history: NetworkHistory::default(),
            gpu_history: RingBuffer::new(),
            gpu_histories: HashMap::new(),
            gpu_detail_histories: HashMap::new(),
            npu_history: RingBuffer::new(),
            npu_histories: HashMap::new(),
            disk_histories: HashMap::new(),
            disk_device_instances: HashMap::new(),
            new_pids: HashMap::new(),
            exited_rows: Vec::new(),
            initialized_lifecycle: false,
            view_rev: 0,
            latest: None,
            deferred_snapshot: None,
            leak_detector: LeakDetector::new(),
            leak_filter_only: false,
            process_watch: ProcessWatchStore::new(),
        }
    }

    pub fn selected_pid(&self) -> Option<u32> {
        self.selected_process.map(|(pid, _)| pid)
    }

    /// Rejects selections captured from an older snapshot after PID reuse.
    pub fn select_process_instance(&mut self, pid: u32, create_time: i64) {
        if self.is_process_live((pid, create_time)) {
            self.selected_process = Some((pid, create_time));
        }
    }

    pub fn select_process(&mut self, pid: u32) {
        self.selected_process = self
            .latest
            .as_ref()
            .and_then(|s| s.processes.iter().find(|p| p.pid == pid))
            .map(|p| (p.pid, p.create_time));
    }

    pub fn leak_alerts(&self) -> &[LeakAlert] {
        self.leak_detector.alerts()
    }

    /// Counts affected instances, not overlapping diagnoses, on an aggregate row.
    pub fn anomaly_count_for_row(&self, row: &ProcessRow, aggregate: bool) -> usize {
        if !aggregate {
            return usize::from(
                self.leak_detector
                    .alert_for(velt_core::ProcessKey::new(row.pid, row.create_time))
                    .is_some(),
            );
        }
        self.latest.as_ref().map_or(0, |s| {
            s.processes
                .iter()
                .filter(|p| {
                    velt_core::same_process_group(
                        &p.name,
                        &p.webview_host_name,
                        &row.name,
                        &row.webview_host_name,
                    ) && self.leak_detector.alert_for((*p).into()).is_some()
                })
                .count()
        })
    }

    /// The titlebar follows new samples even if the process list is frozen.
    pub fn live_snapshot(&self) -> Option<&SystemSnapshot> {
        self.deferred_snapshot.as_deref().or(self.latest.as_deref())
    }

    /// Checks the newest received snapshot, even while the displayed view is frozen.
    pub fn contains_process_instance(&self, key: velt_core::ProcessKey) -> bool {
        self.live_snapshot().is_some_and(|s| {
            s.processes
                .iter()
                .any(|p| velt_core::ProcessKey::from(p) == key)
        })
    }

    pub fn reveal_anomaly(&mut self, key: velt_core::ProcessKey) -> bool {
        if !self.contains_process_instance(key) {
            return false;
        }
        self.paused = false;
        self.ctrl_frozen = false;
        if self.leak_detector.alert_for(key).is_none() {
            self.leak_filter_only = false;
        }
        if let Some(snapshot) = self.deferred_snapshot.take() {
            self.apply_to_view(snapshot);
        }
        self.reveal_process(key.pid)
    }

    pub fn record_process_watch(&mut self, now_secs: u64) -> bool {
        let snap = if self.paused || self.ctrl_frozen {
            self.deferred_snapshot.as_ref()
        } else {
            self.latest.as_ref()
        };
        let Some(snap) = snap else {
            return false;
        };
        if snap.summary.telemetry_pending {
            return false;
        }
        self.process_watch
            .record_with_summary(&snap.processes, Some(&snap.summary), now_secs)
    }

    pub fn toggle_leak_filter(&mut self) -> bool {
        self.leak_filter_only = !self.leak_filter_only;
        if self.leak_filter_only {
            self.filter = ProcessFilter::All;
            if let Some(first_pid) = self.leak_detector.alerts().first().map(|a| a.key.pid) {
                self.reveal_process(first_pid);
            }
        }
        self.view_rev = self.view_rev.wrapping_add(1);
        self.leak_filter_only
    }

    pub fn set_ctrl_frozen(&mut self, frozen: bool) -> bool {
        if self.ctrl_frozen == frozen {
            return false;
        }
        self.ctrl_frozen = frozen;
        self.resume_view_if_ready();
        true
    }

    /// Pause the displayed projection, not telemetry, monitoring or tray updates.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        self.resume_view_if_ready();
    }

    fn resume_view_if_ready(&mut self) {
        if !self.paused
            && !self.ctrl_frozen
            && let Some(snapshot) = self.deferred_snapshot.take()
        {
            self.apply_to_view(snapshot);
        }
    }

    /// Ensures `pid` is visible in `visible_process_items()` by clearing occluding
    /// filters/search and expanding any collapsed category, Normal-mode group, or Pro-mode
    /// tree ancestors. Returns true only if the precise instance is selectable.
    pub fn reveal_process(&mut self, pid: u32) -> bool {
        let Some(snapshot) = self.latest.as_ref() else {
            return false;
        };
        let Some(target) = snapshot.processes.iter().find(|p| p.pid == pid) else {
            return false;
        };
        let target_key = (pid, target.create_time);
        if !self.is_process_live(target_key) {
            return false;
        }
        let target_group_key = target.group_key();
        self.selected_process = Some(target_key);
        self.collapsed_categories[target.category.index()] = false;
        if self.mode == ViewMode::Normal {
            // A group can span categories and is drawn under the first one.
            if let Some(group_category) = snapshot
                .processes
                .iter()
                .filter(|p| p.group_key() == target_group_key)
                .map(|p| p.category.index())
                .min()
            {
                self.collapsed_categories[group_category] = false;
            }
            self.expanded_groups.insert(target_group_key);
        } else if self.tree_view {
            let mut cur_ppid = target.ppid;
            let mut child_time = target.create_time;
            let mut visited = HashSet::new();
            while cur_ppid != 0 && visited.insert(cur_ppid) {
                let Some(parent) = snapshot
                    .processes
                    .iter()
                    .find(|p| p.pid == cur_ppid && p.create_time <= child_time)
                else {
                    break;
                };
                self.collapsed_tree_pids
                    .remove(&(parent.pid, parent.create_time));
                child_time = parent.create_time;
                if parent.ppid == cur_ppid {
                    break;
                }
                cur_ppid = parent.ppid;
            }
        }

        let is_visible = |state: &Self| {
            state
                .visible_process_items()
                .iter()
                .any(|item| item.focus_key(state.mode) == Some(target_key))
        };
        if !is_visible(self) {
            self.search_query.clear();
            self.filter = ProcessFilter::All;
            self.leak_filter_only = false;
        }
        self.view_rev = self.view_rev.wrapping_add(1);
        if !is_visible(self) {
            self.selected_process = None;
            return false;
        }
        true
    }

    pub fn toggle_group_expanded(&mut self, name: &str) {
        let key = velt_core::to_lowercase_unicode(name);
        if !self.expanded_groups.remove(&key) {
            self.expanded_groups.insert(key);
        }
        self.view_rev = self.view_rev.wrapping_add(1);
    }

    /// Selects `col` as the active sort column, toggling direction if already active
    /// or resetting to `col.default_asc()` otherwise.
    pub fn toggle_sort(&mut self, col: SortColumn) {
        if self.sort == col {
            self.sort_asc = !self.sort_asc;
        } else {
            self.sort = col;
            self.sort_asc = col.default_asc();
        }
        self.view_rev = self.view_rev.wrapping_add(1);
    }

    pub fn toggle_tree_node(&mut self, pid: u32) {
        let Some(identity) = self
            .latest
            .as_ref()
            .and_then(|s| s.processes.iter().find(|p| p.pid == pid))
            .map(|p| (p.pid, p.create_time))
        else {
            return;
        };
        if !self.collapsed_tree_pids.remove(&identity) {
            self.collapsed_tree_pids.insert(identity);
        }
        self.view_rev = self.view_rev.wrapping_add(1);
    }

    pub fn toggle_category_collapsed(&mut self, category: ProcessCategory) {
        let idx = category.index();
        self.collapsed_categories[idx] = !self.collapsed_categories[idx];
        self.view_rev = self.view_rev.wrapping_add(1);
    }

    pub const fn is_category_collapsed(&self, category: ProcessCategory) -> bool {
        self.collapsed_categories[category.index()]
    }

    /// Changes the viewed adapter without discarding any samples.
    pub fn select_net_adapter(&mut self, luid: Option<u64>) {
        if self.selected_net_adapter != luid {
            self.selected_net_adapter = luid;
            self.view_rev = self.view_rev.wrapping_add(1);
        }
    }

    pub fn active_net_adapter(&self) -> Option<&NetworkAdapterSample> {
        let luid = self.selected_net_adapter?;
        self.latest
            .as_ref()?
            .summary
            .net_adapters
            .iter()
            .find(|a| a.luid == luid)
    }

    /// A disconnected selection has no series; it never borrows another adapter's traffic.
    pub fn active_net_history(&self) -> Option<&NetworkHistory> {
        match self.selected_net_adapter {
            Some(luid) => self.net_histories.get(&luid),
            None => Some(&self.net_all_history),
        }
    }

    pub fn select_gpu(&mut self, luid: Option<u64>) {
        if self.selected_gpu_luid != luid {
            self.selected_gpu_luid = luid;
            self.view_rev = self.view_rev.wrapping_add(1);
        }
    }

    pub fn select_npu(&mut self, luid: Option<u64>) {
        if self.selected_npu_luid != luid {
            self.selected_npu_luid = luid;
            self.view_rev = self.view_rev.wrapping_add(1);
        }
    }

    pub fn select_disk(&mut self, instance: Option<String>) {
        if self.selected_disk_instance != instance {
            self.selected_disk_instance = instance;
            self.view_rev = self.view_rev.wrapping_add(1);
        }
    }

    pub fn active_gpu<'a>(&self, summary: &'a SystemSummary) -> Option<&'a GpuAdapterSample> {
        if let Some(luid) = self.selected_gpu_luid
            && let Some(found) = summary.gpus.iter().find(|g| g.luid == luid)
        {
            return Some(found);
        }
        summary.gpus.first()
    }

    pub fn active_npu<'a>(&self, summary: &'a SystemSummary) -> Option<&'a NpuAdapterSample> {
        if let Some(luid) = self.selected_npu_luid
            && let Some(found) = summary.npus.iter().find(|n| n.luid == luid)
        {
            return Some(found);
        }
        summary.npus.first()
    }

    pub fn active_disk<'a>(&self, summary: &'a SystemSummary) -> Option<&'a DiskSample> {
        let inst = self.selected_disk_instance.as_deref()?;
        summary.disks.iter().find(|d| d.instance == inst)
    }

    pub fn active_gpu_history(&self) -> &RingBuffer<60> {
        if let Some(luid) = self.selected_gpu_luid
            && let Some(ring) = self.gpu_histories.get(&luid)
        {
            return ring;
        }
        if let Some(primary_luid) = self
            .latest
            .as_ref()
            .and_then(|s| s.summary.gpus.first())
            .map(|g| g.luid)
            && let Some(ring) = self.gpu_histories.get(&primary_luid)
        {
            return ring;
        }
        &self.gpu_history
    }

    pub fn active_gpu_detail_history(&self) -> Option<&GpuEngineHistories> {
        if let Some(luid) = self.selected_gpu_luid
            && let Some(hist) = self.gpu_detail_histories.get(&luid)
        {
            return Some(hist);
        }
        let primary_luid = self
            .latest
            .as_ref()
            .and_then(|s| s.summary.gpus.first())
            .map(|g| g.luid)?;
        self.gpu_detail_histories.get(&primary_luid)
    }

    pub fn active_npu_history(&self) -> &RingBuffer<60> {
        if let Some(luid) = self.selected_npu_luid
            && let Some(ring) = self.npu_histories.get(&luid)
        {
            return ring;
        }
        if let Some(primary_luid) = self
            .latest
            .as_ref()
            .and_then(|s| s.summary.npus.first())
            .map(|n| n.luid)
            && let Some(ring) = self.npu_histories.get(&primary_luid)
        {
            return ring;
        }
        &self.npu_history
    }

    pub fn active_disk_history(&self) -> &RingBuffer<60> {
        if let Some(inst) = self.selected_disk_instance.as_deref()
            && let Some(ring) = self.disk_histories.get(inst)
        {
            return ring;
        }
        &self.disk_history
    }

    pub fn apply_snapshot(&mut self, snapshot: Arc<SystemSnapshot>) {
        if !snapshot.summary.telemetry_pending {
            self.leak_detector
                .update(&snapshot.processes, snapshot.timestamp_ms);
        }
        let utility = snapshot.summary.cpu_source == velt_core::CpuSource::PdhUtility;
        if let Some(cpu) = snapshot.summary.cpu_rate() {
            if self.live_cpu_utility != Some(utility) {
                self.live_cpu_history = RingBuffer::new();
                self.live_cpu_utility = Some(utility);
            }
            self.live_cpu_history
                .push_at(snapshot.timestamp_ms, cpu, false);
        } else {
            self.live_cpu_history = RingBuffer::new();
        }
        if self.paused || self.ctrl_frozen {
            self.deferred_snapshot = Some(snapshot);
            return;
        }
        self.apply_to_view(snapshot);
    }

    fn apply_to_view(&mut self, snapshot: Arc<SystemSnapshot>) {
        self.deferred_snapshot = None;
        self.view_rev = self.view_rev.wrapping_add(1);
        let summary = &snapshot.summary;
        if !summary.telemetry_pending {
            let memory_percent = if summary.memory_total_bytes == 0 {
                0.0
            } else {
                (summary.memory_used_bytes as f64 / summary.memory_total_bytes as f64 * 100.0)
                    as f32
            };
            let now = snapshot.timestamp_ms;
            if let Some(cpu) = summary.cpu_rate() {
                let next_cpu_mode = match summary.cpu_source {
                    velt_core::CpuSource::PdhUtility => Some(true),
                    velt_core::CpuSource::PdhTime | velt_core::CpuSource::NtFallback => Some(false),
                    velt_core::CpuSource::Pending => None,
                };
                if let (Some(prev), Some(next)) = (self.last_cpu_utility_mode, next_cpu_mode)
                    && prev != next
                {
                    // Avoid mixing Utility and Time/NT utilization scales in a single curve.
                    self.cpu_history = RingBuffer::new();
                }
                if next_cpu_mode.is_some() {
                    self.last_cpu_utility_mode = next_cpu_mode;
                }
                self.cpu_history.push_at(now, cpu, false);
                let cpu_time = summary.cpu_time_rate().unwrap_or(cpu);
                let kernel_sum: f32 = snapshot.processes.iter().map(|p| p.kernel_percent).sum();
                self.kernel_cpu_history
                    .push_at(now, kernel_sum.clamp(0.0, cpu_time), false);
                if !summary.per_core_cpu.is_empty() {
                    self.per_core_cpu_history
                        .resize_with(summary.per_core_cpu.len(), RingBuffer::new);
                    for (history, &value) in self
                        .per_core_cpu_history
                        .iter_mut()
                        .zip(&summary.per_core_cpu)
                    {
                        history.push_at(now, value, false);
                    }
                }
            } else {
                // The next comparable interval starts a new series. Never interpolate
                // through a missing counter, even across a single dropped second.
                self.cpu_history = RingBuffer::new();
                self.kernel_cpu_history = RingBuffer::new();
                self.per_core_cpu_history.clear();
                self.last_cpu_utility_mode = None;
            }
            self.mem_history.push_at(now, memory_percent, false);
            if summary.disk_throughput_available {
                self.disk_history.push_at(
                    now,
                    summary.disk_total_bytes_per_sec as f32 / (1024.0 * 1024.0),
                    true,
                );
            } else {
                self.disk_history.gap_at(now);
            }
            if summary.disk_active_available {
                self.disk_active_history.push_at(
                    now,
                    summary.disk_active_percent.clamp(0.0, 100.0),
                    false,
                );
            } else {
                self.disk_active_history.gap_at(now);
            }
            if !summary.disks.is_empty() {
                for disk in &summary.disks {
                    let Some(dev_num) = disk.device_number else {
                        continue;
                    };
                    if let Some(old_instance) = self.disk_device_instances.get(&dev_num)
                        && old_instance != &disk.instance
                        && !summary.disks.iter().any(|d| d.instance == *old_instance)
                    {
                        if let Some(hist) = self.disk_histories.remove(old_instance) {
                            self.disk_histories
                                .entry(disk.instance.clone())
                                .or_insert(hist);
                        }
                        if self.selected_disk_instance.as_deref() == Some(old_instance.as_str()) {
                            self.selected_disk_instance = Some(disk.instance.clone());
                        }
                    }
                }
                self.disk_histories
                    .retain(|instance, _| summary.disks.iter().any(|d| &d.instance == instance));
                self.disk_device_instances.retain(|dev_num, _| {
                    summary
                        .disks
                        .iter()
                        .any(|d| d.device_number == Some(*dev_num))
                });
                for disk in &summary.disks {
                    if let Some(dev_num) = disk.device_number {
                        self.disk_device_instances
                            .insert(dev_num, disk.instance.clone());
                    }
                }
                if self
                    .selected_disk_instance
                    .as_ref()
                    .is_some_and(|instance| !summary.disks.iter().any(|d| &d.instance == instance))
                {
                    self.selected_disk_instance = None;
                }
            } else {
                for history in self.disk_histories.values_mut() {
                    history.gap_at(now);
                }
            }
            if let Some(rate) = summary.widget_gpu_rate() {
                self.gpu_history.push_at(now, rate, false);
            } else {
                self.gpu_history.gap_at(now);
            }
            if let Some((rx, tx)) = summary.network_rates() {
                if self.latest.as_ref().is_some_and(|old| {
                    old.summary.active_net_adapter_luid != summary.active_net_adapter_luid
                }) {
                    self.net_history = RingBuffer::new();
                }
                self.net_history.push_at(
                    now,
                    rx.saturating_add(tx) as f32 / (1024.0 * 1024.0),
                    true,
                );
            } else {
                self.net_history = RingBuffer::new();
            }
            if summary.network_status == velt_core::SampleStatus::Ready {
                self.net_histories
                    .retain(|luid, _| summary.net_adapters.iter().any(|a| a.luid == *luid));
                let has_hardware = summary.net_adapters.iter().any(|a| a.is_hardware);
                let (mut rx, mut tx) = (0_u64, 0_u64);
                for adapter in &summary.net_adapters {
                    if summary.net_pending_luids.contains(&adapter.luid) {
                        if let Some(history) = self.net_histories.get_mut(&adapter.luid) {
                            history.gap_at(now);
                        }
                        continue;
                    }
                    self.net_histories.entry(adapter.luid).or_default().push(
                        now,
                        adapter.rx_bytes_per_sec,
                        adapter.tx_bytes_per_sec,
                    );
                    if adapter.is_hardware || !has_hardware {
                        rx = rx.saturating_add(adapter.rx_bytes_per_sec);
                        tx = tx.saturating_add(adapter.tx_bytes_per_sec);
                    }
                }
                if summary.network_availability_for(None) == velt_core::NetworkAvailability::Ready {
                    self.net_all_history.push(now, rx, tx);
                } else {
                    self.net_all_history.gap_at(now);
                }
            } else {
                self.net_all_history.gap_at(now);
                for history in self.net_histories.values_mut() {
                    history.gap_at(now);
                }
            }
            if !summary.gpu_pending {
                self.gpu_histories
                    .retain(|luid, _| summary.gpus.iter().any(|g| g.luid == *luid));
                self.gpu_detail_histories
                    .retain(|luid, _| summary.gpus.iter().any(|g| g.luid == *luid));
                for gpu in &summary.gpus {
                    self.gpu_histories.entry(gpu.luid).or_default().push_at(
                        now,
                        gpu.utilization_percent,
                        false,
                    );
                    self.gpu_detail_histories
                        .entry(gpu.luid)
                        .or_default()
                        .push(now, gpu);
                }
                if let Some(npu) = summary.npus.first() {
                    self.npu_history
                        .push_at(now, npu.utilization_percent, false);
                } else {
                    self.npu_history.gap_at(now);
                }
                self.npu_histories
                    .retain(|luid, _| summary.npus.iter().any(|n| n.luid == *luid));
                for npu in &summary.npus {
                    self.npu_histories.entry(npu.luid).or_default().push_at(
                        now,
                        npu.utilization_percent,
                        false,
                    );
                }
            } else {
                self.npu_history.gap_at(now);
                for history in self
                    .gpu_histories
                    .values_mut()
                    .chain(self.npu_histories.values_mut())
                {
                    history.gap_at(now);
                }
                for history in self.gpu_detail_histories.values_mut() {
                    history.gap_at(now);
                }
            }
            for disk in &summary.disks {
                if !disk.throughput_available {
                    if let Some(history) = self.disk_histories.get_mut(&disk.instance) {
                        history.gap_at(now);
                    }
                    continue;
                }
                let mb_per_sec =
                    disk.read_bytes_per_sec
                        .saturating_add(disk.write_bytes_per_sec) as f32
                        / (1024.0 * 1024.0);
                self.disk_histories
                    .entry(disk.instance.clone())
                    .or_default()
                    .push_at(now, mb_per_sec, true);
            }
        }

        let now = snapshot.timestamp_ms;
        self.new_pids
            .retain(|_, born_at| now.saturating_sub(*born_at) <= 2000);
        self.exited_rows
            .retain(|(_, died_at)| now.saturating_sub(*died_at) <= 2000);
        if self.exited_rows.capacity() > 64
            && self.exited_rows.len() < self.exited_rows.capacity() / 2
        {
            self.exited_rows.shrink_to(self.exited_rows.len().max(64));
        }

        let curr_pids: HashSet<(u32, i64)> = snapshot
            .processes
            .iter()
            .map(|p| (p.pid, p.create_time))
            .collect();
        self.collapsed_tree_pids.retain(|id| curr_pids.contains(id));
        if !self.expanded_groups.is_empty() {
            let live_groups: HashSet<String> =
                snapshot.processes.iter().map(|p| p.group_key()).collect();
            self.expanded_groups.retain(|k| live_groups.contains(k));
        }
        if self
            .selected_process
            .is_some_and(|id| !curr_pids.contains(&id))
        {
            self.selected_process = None;
        }
        if self.initialized_lifecycle {
            if let Some(prev) = &self.latest {
                let prev_pids: HashSet<(u32, i64)> = prev
                    .processes
                    .iter()
                    .map(|p| (p.pid, p.create_time))
                    .collect();
                for p in &snapshot.processes {
                    if !prev_pids.contains(&(p.pid, p.create_time)) {
                        self.new_pids.insert((p.pid, p.create_time), now);
                    }
                }
                for p in &prev.processes {
                    if !curr_pids.contains(&(p.pid, p.create_time)) {
                        let mut row = ProcessRow::from_snapshot(p, &prev.summary);
                        // A disappearing row is a visual transition, not a live I/O sample.
                        row.io_pending = true;
                        row.net_status = velt_core::RateStatus::Unavailable;
                        row.gpu_status = velt_core::RateStatus::Unavailable;
                        row.net_bps = 0;
                        row.disk_bytes_per_sec = 0;
                        self.exited_rows.push((row, now));
                    }
                }
            }
        } else {
            self.initialized_lifecycle = true;
        }

        self.latest = Some(snapshot);
    }

    pub fn is_process_live(&self, identity: (u32, i64)) -> bool {
        self.latest.as_ref().is_some_and(|s| {
            s.processes
                .iter()
                .any(|p| (p.pid, p.create_time) == identity)
        }) && (self.deferred_snapshot.is_none()
            || self.contains_process_instance(velt_core::ProcessKey::new(identity.0, identity.1)))
    }

    fn row_matches_filter(&self, row: &ProcessRow, query: &str) -> bool {
        let port_query = query.strip_prefix(':');
        let matches_filter = match self.filter {
            ProcessFilter::All => true,
            ProcessFilter::App => row.group == ProcessGroup::App,
            ProcessFilter::Background => row.group == ProcessGroup::Background,
            ProcessFilter::System => {
                row.category == ProcessCategory::Windows || row.group == ProcessGroup::System
            }
            ProcessFilter::HighUsage => {
                row.cpu_percent >= 3.0 || row.memory_bytes >= 512 * 1024 * 1024
            }
        };
        let glob = query.contains('*') || query.contains('?');
        let matches_query = if let Some(pq) = port_query {
            row.primary_port
                .is_some_and(|port| pq.is_empty() || pq.parse::<u16>() == Ok(port))
        } else {
            query.is_empty()
                || process_text_matches(&row.name, query, glob)
                || process_text_matches(&row.desc, query, glob)
                || process_text_matches(&row.window_title, query, glob)
                || row
                    .subprocess_role
                    .is_some_and(|r| process_text_matches(r.label(), query, glob))
                || (!row.webview_host_name.is_empty()
                    && (process_text_matches(&row.webview_host_name, query, glob)
                        || process_text_matches("webview2", query, glob)))
                || row.pid.to_string().contains(query)
                || row
                    .primary_port
                    .is_some_and(|p| p.to_string().contains(query))
        };
        matches_filter && matches_query
    }

    pub fn visible_rows(&self) -> Vec<ProcessRow> {
        // Query results represent the actual matching instances, not the
        // largest sibling of a same-name group.
        let rows = self.project_process_rows(
            self.mode == ViewMode::Normal && self.search_query.trim().is_empty(),
        );
        if self.mode == ViewMode::Pro && self.tree_view {
            tree_rows(rows)
        } else {
            rows
        }
    }

    /// Snapshot-only projection, independent of category, tree and group folds.
    pub fn matching_process_instances(&self) -> Vec<ProcessRow> {
        let mut rows = self.project_process_rows(false);
        let mut seen = HashSet::with_capacity(rows.len());
        rows.retain(|row| seen.insert((row.pid, row.create_time)));
        rows
    }

    fn project_process_rows(&self, grouped: bool) -> Vec<ProcessRow> {
        let Some(snapshot) = &self.latest else {
            return Vec::new();
        };
        let query = velt_core::to_lowercase_unicode(self.search_query.trim());
        let exact_port = query.strip_prefix(':').filter(|p| !p.is_empty());
        let mut primary_ports: HashMap<u32, u16> = HashMap::new();
        for port in &snapshot.ports {
            if exact_port.is_some_and(|q| q.parse::<u16>() != Ok(port.local_port)) {
                continue;
            }
            primary_ports
                .entry(port.pid)
                .and_modify(|current| *current = (*current).min(port.local_port))
                .or_insert(port.local_port);
        }
        let mut rows = if grouped {
            aggregate(
                &snapshot.processes,
                &primary_ports,
                &snapshot.summary.gpu_process_engines,
                &snapshot.summary,
            )
        } else {
            snapshot
                .processes
                .iter()
                .map(|process| {
                    let mut row = ProcessRow::from_snapshot(process, &snapshot.summary);
                    row.primary_port = primary_ports.get(&process.pid).copied();
                    row
                })
                .collect()
        };
        rows.retain(|row| {
            self.row_matches_filter(row, &query)
                && (!self.leak_filter_only || self.anomaly_count_for_row(row, grouped) > 0)
        });
        sort_rows(&mut rows, self.sort, self.sort_asc, false);
        rows
    }

    pub fn visible_process_items(&self) -> Vec<ProcessListItem> {
        let Some(snapshot) = &self.latest else {
            return Vec::new();
        };
        let has_search = !self.search_query.trim().is_empty();
        if self.mode == ViewMode::Pro && self.tree_view {
            let rows = self.visible_rows();
            let mut items = Vec::with_capacity(rows.len());
            let mut skip_depth: Option<u16> = None;
            let mut rows = rows.into_iter().peekable();
            while let Some(row) = rows.next() {
                if let Some(d) = skip_depth {
                    if row.depth > d {
                        continue;
                    }
                    skip_depth = None;
                }
                let has_children = rows.peek().is_some_and(|next| next.depth > row.depth);
                let is_collapsed = !has_search
                    && has_children
                    && self
                        .collapsed_tree_pids
                        .contains(&(row.pid, row.create_time));
                if is_collapsed {
                    skip_depth = Some(row.depth);
                }
                items.push(ProcessListItem {
                    lifecycle: if self.new_pids.contains_key(&(row.pid, row.create_time)) {
                        LifecycleState::New
                    } else {
                        LifecycleState::Normal
                    },
                    row,
                    category_header: None,
                    is_group_child: false,
                    has_children,
                    is_expanded: has_children && !is_collapsed,
                });
            }
            return items;
        }

        let rows = self.visible_rows();
        let mut primary_ports: HashMap<u32, u16> = HashMap::new();
        let mut expanded_children: HashMap<&str, Vec<&ProcessSample>> = HashMap::new();
        if self.mode == ViewMode::Normal
            && self.search_query.trim().is_empty()
            && !self.expanded_groups.is_empty()
        {
            for port in &snapshot.ports {
                primary_ports
                    .entry(port.pid)
                    .and_modify(|current| *current = (*current).min(port.local_port))
                    .or_insert(port.local_port);
            }
            for process in &snapshot.processes {
                if let Some(group_key) = self.expanded_groups.get(&process.group_key()) {
                    expanded_children
                        .entry(group_key.as_str())
                        .or_default()
                        .push(process);
                }
            }
        }

        let push_process_row =
            |items: &mut Vec<ProcessListItem>,
             row: ProcessRow,
             expanded_children: &mut HashMap<&str, Vec<&ProcessSample>>| {
                let has_children = self.mode == ViewMode::Normal && row.child_count > 1;
                let expanded_key = if has_children && !self.expanded_groups.is_empty() {
                    self.expanded_groups
                        .get(&row.group_key())
                        .map(String::as_str)
                } else {
                    None
                };
                let is_expanded = expanded_key.is_some();
                let lifecycle = if self.new_pids.contains_key(&(row.pid, row.create_time)) {
                    LifecycleState::New
                } else {
                    LifecycleState::Normal
                };
                items.push(ProcessListItem {
                    row,
                    category_header: None,
                    is_group_child: false,
                    has_children,
                    is_expanded,
                    lifecycle,
                });
                if let Some(key) = expanded_key {
                    let mut children: Vec<ProcessRow> = expanded_children
                        .remove(key)
                        .into_iter()
                        .flatten()
                        .map(|p| {
                            let mut child = ProcessRow::from_snapshot(p, &snapshot.summary);
                            child.primary_port = primary_ports.get(&p.pid).copied();
                            child
                        })
                        .collect();
                    sort_rows(&mut children, self.sort, self.sort_asc, true);
                    for child in children {
                        let child_life =
                            if self.new_pids.contains_key(&(child.pid, child.create_time)) {
                                LifecycleState::New
                            } else {
                                LifecycleState::Normal
                            };
                        items.push(ProcessListItem {
                            row: child,
                            category_header: None,
                            is_group_child: true,
                            has_children: false,
                            is_expanded: false,
                            lifecycle: child_life,
                        });
                    }
                }
            };

        let mut items = Vec::with_capacity(rows.len() + 3);
        let mut buckets: [Vec<ProcessRow>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        for row in rows {
            buckets[row.category.index()].push(row);
        }
        for (cat, bucket) in ProcessCategory::ALL.into_iter().zip(buckets) {
            if bucket.is_empty() {
                continue;
            }
            let collapsed = !has_search && self.is_category_collapsed(cat);
            items.push(ProcessListItem {
                row: ProcessRow::empty_header(),
                category_header: Some(CategoryHeader {
                    category: cat,
                    count: bucket.len(),
                    collapsed,
                }),
                is_group_child: false,
                has_children: false,
                is_expanded: false,
                lifecycle: LifecycleState::Normal,
            });
            if !collapsed {
                for row in bucket {
                    push_process_row(&mut items, row, &mut expanded_children);
                }
            }
        }
        let query = velt_core::to_lowercase_unicode(self.search_query.trim());
        for (exited, _) in self.exited_rows.iter().filter(|(row, _)| {
            !self.leak_filter_only
                && (has_search || !self.is_category_collapsed(row.category))
                && self.row_matches_filter(row, &query)
        }) {
            items.push(ProcessListItem {
                row: exited.clone(),
                category_header: None,
                is_group_child: false,
                has_children: false,
                is_expanded: false,
                lifecycle: LifecycleState::Exited,
            });
        }
        items
    }

    pub fn aggregate_user_sessions(&self, sessions: &[UserSession]) -> Vec<UserSessionRow> {
        let query = velt_core::to_lowercase_unicode(self.search_query.trim());
        let session_id_query = query.strip_prefix('#').map(str::parse::<u32>);
        #[derive(Default)]
        struct SessionTotals {
            cpu: f32,
            mem: u64,
            disk: u64,
            net: u64,
            net_status: Option<velt_core::RateStatus>,
            gpu_status: Option<velt_core::RateStatus>,
            gpu: f32,
            count: u32,
            sampled_count: u32,
        }
        let mut per_session: HashMap<u32, SessionTotals> = HashMap::new();
        if let Some(snapshot) = &self.latest {
            let pending: HashSet<_> = snapshot.summary.pid_rates_pending.iter().copied().collect();
            for p in &snapshot.processes {
                let totals = per_session.entry(p.session_id).or_default();
                totals.cpu += p.cpu_percent;
                totals.mem = totals.mem.saturating_add(p.private_working_set);
                totals.disk = totals.disk.saturating_add(p.disk_bytes_per_sec);
                let status = snapshot.summary.net_status_for(p.into());
                if status.measured() {
                    totals.net = totals.net.saturating_add(p.net_bps);
                }
                totals.net_status = Some(totals.net_status.map_or(status, |s| s.merge(status)));
                let gpu = snapshot.summary.gpu_status_for(p);
                totals.gpu_status = Some(totals.gpu_status.map_or(gpu, |s| s.merge(gpu)));
                if gpu.measured() {
                    totals.gpu += p.gpu_percent;
                }
                totals.count = totals.count.saturating_add(1);
                if !pending.contains(&velt_core::ProcessKey::from(p)) {
                    totals.sampled_count += 1;
                }
            }
        }
        sessions
            .iter()
            .filter(|s| {
                if let Some(id) = &session_id_query {
                    return id.as_ref().ok() == Some(&s.session_id);
                }
                query.is_empty()
                    || velt_core::to_lowercase_unicode(&s.username).contains(&query)
                    || velt_core::to_lowercase_unicode(&s.domain).contains(&query)
                    || (!s.domain.is_empty()
                        && query.contains('\\')
                        && velt_core::to_lowercase_unicode(&format!(
                            "{}\\{}",
                            s.domain, s.username
                        ))
                        .contains(&query))
                    || velt_core::to_lowercase_unicode(&s.session_name).contains(&query)
                    || s.session_id.to_string().contains(&query)
            })
            .map(|s| {
                let totals = per_session.get(&s.session_id);
                UserSessionRow {
                    session_id: s.session_id,
                    username: s.username.clone(),
                    domain: s.domain.clone(),
                    session_name: s.session_name.clone(),
                    state: s.state,
                    cpu_percent: totals.map_or(0.0, |s| s.cpu),
                    memory_bytes: totals.map_or(0, |s| s.mem),
                    disk_bytes_per_sec: totals.map_or(0, |s| s.disk),
                    net_bytes_per_sec: totals.map_or(0, |s| s.net),
                    net_status: totals
                        .and_then(|t| t.net_status)
                        .unwrap_or(velt_core::RateStatus::Unavailable),
                    gpu_percent: totals.map_or(0.0, |s| s.gpu),
                    gpu_status: totals
                        .and_then(|s| s.gpu_status)
                        .unwrap_or(velt_core::RateStatus::Unavailable),
                    process_count: totals.map_or(0, |s| s.count),
                    all_rates_pending: totals.is_some_and(|s| s.sampled_count == 0),
                }
            })
            .collect()
    }

    pub fn visible_services<'a>(&self, services: &'a [ServiceInfo]) -> Vec<&'a ServiceInfo> {
        let query = velt_core::to_lowercase_unicode(self.search_query.trim());
        services
            .iter()
            .filter(|s| service_matches_normalized_query(s, &query))
            .collect()
    }

    pub fn visible_ports(&self) -> Vec<&ListeningPort> {
        let Some(snapshot) = &self.latest else {
            return Vec::new();
        };
        let query = velt_core::to_lowercase_unicode(self.search_query.trim());
        snapshot
            .ports
            .iter()
            .filter(|port| {
                query.is_empty()
                    || port.local_port.to_string().contains(&query)
                    || velt_core::to_lowercase_unicode(&port.process_name).contains(&query)
                    || port.pid.to_string().contains(&query)
            })
            .collect()
    }
}

fn service_matches_normalized_query(service: &ServiceInfo, query: &str) -> bool {
    query.is_empty()
        || velt_core::to_lowercase_unicode(&service.name).contains(query)
        || velt_core::to_lowercase_unicode(&service.display_name).contains(query)
        || velt_core::to_lowercase_unicode(&service.description).contains(query)
        || service
            .pid
            .is_some_and(|pid| pid.to_string().contains(query))
}

pub fn service_matches_query(service: &ServiceInfo, query: &str) -> bool {
    let normalized = velt_core::to_lowercase_unicode(query.trim());
    service_matches_normalized_query(service, &normalized)
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum TextSortKey {
    Ascending(Vec<u8>),
    Descending(std::cmp::Reverse<Vec<u8>>),
}

#[inline(never)]
fn sort_rows(rows: &mut [ProcessRow], sort: SortColumn, asc: bool, is_group_child: bool) {
    if matches!(
        sort,
        SortColumn::Name | SortColumn::User | SortColumn::Description
    ) {
        rows.sort_by_cached_key(|row| {
            let text = velt_core::locale_sort_key(match sort {
                SortColumn::Name => row.visible_sort_name(is_group_child),
                SortColumn::User => row.user.as_ref(),
                _ => row.desc.as_ref(),
            });
            let key = if asc {
                TextSortKey::Ascending(text)
            } else {
                TextSortKey::Descending(std::cmp::Reverse(text))
            };
            (key, row.pid)
        });
        return;
    }

    rows.sort_unstable_by(|a, b| {
        let cmp = match sort {
            SortColumn::Memory => a.memory_bytes.cmp(&b.memory_bytes),
            SortColumn::Cpu => a.cpu_percent.total_cmp(&b.cpu_percent),
            SortColumn::Gpu => {
                if a.gpu_status.measured() != b.gpu_status.measured() {
                    return b.gpu_status.measured().cmp(&a.gpu_status.measured());
                }
                a.gpu_percent.total_cmp(&b.gpu_percent)
            }
            SortColumn::Disk => {
                if a.io_pending != b.io_pending {
                    return a.io_pending.cmp(&b.io_pending);
                }
                a.disk_bytes_per_sec.cmp(&b.disk_bytes_per_sec)
            }
            SortColumn::Net => {
                if a.net_status.measured() != b.net_status.measured() {
                    return b.net_status.measured().cmp(&a.net_status.measured());
                }
                a.net_bps.cmp(&b.net_bps)
            }
            SortColumn::Threads => a.threads.cmp(&b.threads).then(a.handles.cmp(&b.handles)),
            SortColumn::Pid => a.pid.cmp(&b.pid),
            SortColumn::Status => a
                .status_label()
                .unwrap_or("")
                .cmp(b.status_label().unwrap_or("")),
            SortColumn::Port => match (a.primary_port, b.primary_port) {
                (Some(pa), Some(pb)) => pa.cmp(&pb),
                // Missing ports stay last in both directions.
                _ => {
                    return b
                        .primary_port
                        .is_some()
                        .cmp(&a.primary_port.is_some())
                        .then(a.pid.cmp(&b.pid));
                }
            },
            SortColumn::Arch => a.arch.cmp(&b.arch),
            SortColumn::Name | SortColumn::User | SortColumn::Description => {
                std::cmp::Ordering::Equal
            }
        };
        (if asc { cmp } else { cmp.reverse() }).then(a.pid.cmp(&b.pid))
    });
}

fn tree_rows(rows: Vec<ProcessRow>) -> Vec<ProcessRow> {
    let indices: HashMap<_, _> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| (row.pid, i))
        .collect();
    let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut roots = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let parent = indices.get(&row.ppid).filter(|&&parent| {
            row.ppid != 0 && parent != index && rows[parent].create_time <= row.create_time
        });
        if let Some(&parent) = parent {
            children.entry(parent).or_default().push(index);
        } else {
            roots.push(index);
        }
    }
    let mut result = Vec::with_capacity(rows.len());
    let mut rows: Vec<_> = rows.into_iter().map(Some).collect();
    let mut stack = Vec::new();
    // Remaining components may be cycles with no natural root.
    for root in roots.into_iter().chain(0..rows.len()) {
        stack.push((root, 0u16));
        while let Some((index, depth)) = stack.pop() {
            let Some(mut row) = rows.get_mut(index).and_then(Option::take) else {
                continue;
            };
            row.depth = depth;
            result.push(row);
            if let Some(children) = children.get(&index) {
                stack.extend(
                    children
                        .iter()
                        .rev()
                        .map(|&child| (child, depth.saturating_add(1))),
                );
            }
        }
    }
    result
}

fn aggregate(
    processes: &[ProcessSample],
    primary_ports: &HashMap<u32, u16>,
    engines: &[velt_core::GpuProcessEngine],
    summary: &SystemSummary,
) -> Vec<ProcessRow> {
    let mut groups: HashMap<String, (ProcessRow, u64)> = HashMap::new();
    for process in processes {
        let is_pending = summary.process_rates_pending(ProcessKey::from(process));
        match groups.entry(process.group_key()) {
            Entry::Vacant(entry) => {
                let mut row = ProcessRow::from_snapshot(process, summary);
                row.primary_port = primary_ports.get(&process.pid).copied();
                row.all_members_pending = is_pending;
                entry.insert((row, process.private_working_set));
            }
            Entry::Occupied(mut entry) => {
                let (row, largest_memory) = entry.get_mut();
                row.all_members_pending &= is_pending;
                row.io_pending &= is_pending;
                if process.private_working_set > *largest_memory
                    || (process.private_working_set == *largest_memory && process.pid < row.pid)
                {
                    row.pid = process.pid;
                    row.ppid = process.ppid;
                    row.create_time = process.create_time;
                    row.exe_path.clone_from(&process.exe_path);
                    row.user.clone_from(&process.user);
                    row.session_id = process.session_id;
                    row.arch.clone_from(&process.arch);
                    row.name.clone_from(&process.name);
                    row.desc.clone_from(&process.file_description);
                    row.group = process.group;
                    row.integrity.clone_from(&process.integrity);
                    row.window_title.clone_from(&process.window_title);
                    row.subprocess_role = process.subprocess_role;
                    row.semantic_tag.clone_from(&process.semantic_tag);
                    row.command_line.clone_from(&process.command_line);
                    row.file_version.clone_from(&process.file_version);
                    if !process.webview_host_name.is_empty() {
                        row.webview_host_name.clone_from(&process.webview_host_name);
                    }
                    if !process.webview_host_exe_path.is_empty() {
                        row.webview_host_exe_path
                            .clone_from(&process.webview_host_exe_path);
                    }
                    *largest_memory = process.private_working_set;
                } else {
                    if row.webview_host_name.is_empty() && !process.webview_host_name.is_empty() {
                        row.webview_host_name.clone_from(&process.webview_host_name);
                    }
                    if row.webview_host_exe_path.is_empty()
                        && !process.webview_host_exe_path.is_empty()
                    {
                        row.webview_host_exe_path
                            .clone_from(&process.webview_host_exe_path);
                    }
                }
                row.child_count += 1;
                row.cpu_percent += process.cpu_percent;
                let gpu = summary.gpu_status_for(process);
                row.gpu_status = row.gpu_status.merge(gpu);
                if gpu.measured() {
                    row.gpu_percent = row.gpu_percent.max(process.gpu_percent);
                }
                row.memory_bytes = row.memory_bytes.saturating_add(process.private_working_set);
                if !is_pending {
                    row.disk_bytes_per_sec = row
                        .disk_bytes_per_sec
                        .saturating_add(process.disk_bytes_per_sec);
                }
                let status = summary.net_status_for(process.into());
                row.net_status = row.net_status.merge(status);
                if status.measured() {
                    row.net_bps = row.net_bps.saturating_add(process.net_bps);
                }
                row.threads = row.threads.saturating_add(process.threads);
                row.handles = row.handles.saturating_add(process.handles);
                row.commit_bytes = row.commit_bytes.saturating_add(process.commit_bytes);
                row.kernel_percent += process.kernel_percent;
                row.user_percent += process.user_percent;
                row.context_switches = row
                    .context_switches
                    .saturating_add(process.context_switches);
                row.hard_faults = row.hard_faults.saturating_add(process.hard_faults);
                row.paged_pool_bytes = row
                    .paged_pool_bytes
                    .saturating_add(process.paged_pool_bytes);
                row.non_paged_pool_bytes = row
                    .non_paged_pool_bytes
                    .saturating_add(process.non_paged_pool_bytes);
                row.gpu_dedicated_bytes = row
                    .gpu_dedicated_bytes
                    .saturating_add(process.gpu_dedicated_bytes);
                row.gpu_shared_bytes = row
                    .gpu_shared_bytes
                    .saturating_add(process.gpu_shared_bytes);

                row.read_total_bytes = row
                    .read_total_bytes
                    .saturating_add(process.read_total_bytes);
                row.write_total_bytes = row
                    .write_total_bytes
                    .saturating_add(process.write_total_bytes);
                row.is_suspended &= process.is_suspended;
                row.is_efficiency_mode |= process.is_efficiency_mode;
                row.is_hung |= process.is_hung;
                row.has_visible_window |= process.has_visible_window;
                if process.category.index() < row.category.index() {
                    row.category = process.category;
                }
                row.primary_port = row
                    .primary_port
                    .into_iter()
                    .chain(primary_ports.get(&process.pid).copied())
                    .min();
            }
        }
    }
    let pid_groups: HashMap<_, _> = processes.iter().map(|p| (p.pid, p.group_key())).collect();
    let mut engine_totals = HashMap::<(&str, u64, u32, u32), f32>::new();
    for engine in engines {
        if let Some(name) = pid_groups.get(&engine.pid) {
            *engine_totals
                .entry((name, engine.luid, engine.physical, engine.engine))
                .or_default() += engine.utilization_percent;
        }
    }
    for ((name, _, _, _), total) in engine_totals {
        if let Some((row, _)) = groups.get_mut(name) {
            row.gpu_percent = row.gpu_percent.max(total.min(100.0));
        }
    }
    groups.into_values().map(|(row, _)| row).collect()
}

/// Stabilizes siblings in O(n), keeping each group and subtree contiguous.
pub fn stabilize_process_list_order(
    prev_items: &[ProcessListItem],
    next_items: &mut Vec<ProcessListItem>,
) {
    #[derive(Hash, PartialEq, Eq)]
    enum Key {
        Category(usize),
        Group(String),
        Process(u32, i64, bool),
    }
    let key = |item: &ProcessListItem| {
        if let Some(header) = item.category_header {
            Key::Category(header.category.index())
        } else if item.row.child_count > 1 && !item.is_group_child {
            Key::Group(item.row.group_key())
        } else {
            Key::Process(item.row.pid, item.row.create_time, item.is_group_child)
        }
    };
    let count = next_items.len();
    let indices: HashMap<_, _> = next_items
        .iter()
        .enumerate()
        .map(|(i, item)| (key(item), i))
        .collect();
    let mut parents = vec![count; count];
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut in_category = false;
    for (i, item) in next_items.iter().enumerate() {
        let depth = if item.category_header.is_some() {
            in_category = true;
            0
        } else if item.lifecycle == LifecycleState::Exited {
            in_category = false;
            0
        } else if in_category {
            1 + usize::from(item.is_group_child)
        } else {
            usize::from(item.row.depth)
        };
        while stack.last().is_some_and(|&(_, d)| d >= depth) {
            stack.pop();
        }
        if let Some(&(parent, _)) = stack.last() {
            parents[i] = parent;
        }
        stack.push((i, depth));
    }
    let mut children = vec![Vec::new(); count + 1];
    let mut placed = vec![false; count];
    for prev in prev_items {
        if let Some(&i) = indices.get(&key(prev))
            && !placed[i]
        {
            children[parents[i]].push(i);
            placed[i] = true;
        }
    }
    for i in 0..count {
        if !placed[i] {
            children[parents[i]].push(i);
        }
    }
    let mut pool: Vec<_> = next_items.drain(..).map(Some).collect();
    let mut pending: Vec<_> = children[count].iter().rev().copied().collect();
    while let Some(i) = pending.pop() {
        if let Some(item) = pool[i].take() {
            next_items.push(item);
        }
        pending.extend(children[i].iter().rev().copied());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PortProtoFilter {
    #[default]
    All,
    Tcp,
    TcpV6,
    Udp,
    UdpV6,
}

impl PortProtoFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => velt_core::i18n::strings().state.filter_all_protocols,
            Self::Tcp => "TCP",
            Self::TcpV6 => "TCPv6",
            Self::Udp => "UDP",
            Self::UdpV6 => "UDPv6",
        }
    }

    pub fn matches(self, port: &ListeningPort) -> bool {
        let is_v6 = port.local_addr.contains(':');
        match self {
            Self::All => true,
            Self::Tcp => port.protocol == PortProtocol::Tcp && !is_v6,
            Self::TcpV6 => port.protocol == PortProtocol::Tcp && is_v6,
            Self::Udp => port.protocol == PortProtocol::Udp && !is_v6,
            Self::UdpV6 => port.protocol == PortProtocol::Udp && is_v6,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PortStateFilter {
    #[default]
    All,
    Listening,
    Bound,
}

impl PortStateFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => velt_core::i18n::strings().state.filter_all_states,
            Self::Listening => "LISTENING",
            Self::Bound => "BOUND",
        }
    }

    pub fn matches(self, port: &ListeningPort) -> bool {
        match self {
            Self::All => true,
            Self::Listening => port.state.eq_ignore_ascii_case("LISTENING"),
            Self::Bound => port.state.eq_ignore_ascii_case("BOUND"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortDisplayItem {
    GroupHeader {
        process_name: String,
        pid: u32,
        count: usize,
        expanded: bool,
    },
    Port(usize),
}

/// Whether the binding covers all local interfaces of its address family.
/// This does not indicate whether a firewall permits remote access.
pub fn is_wildcard_port_address(addr: &str) -> bool {
    matches!(addr, "0.0.0.0" | "::" | "*")
}

/// Shared by the port list, count, and CSV export. Paper retains separate
/// filters for IPv4 and IPv6.
pub fn filter_port_indices(
    ports: &[ListeningPort],
    query: &str,
    proto_filter: PortProtoFilter,
    state_filter: PortStateFilter,
) -> Vec<usize> {
    let mut matched = Vec::new();
    filter_port_indices_into(
        ports,
        query,
        state_filter,
        |p| proto_filter.matches(p),
        &mut matched,
    );
    matched
}

/// Reuses the caller's buffer. The predicate adds the view's binding and
/// protocol filters without changing what a text query means.
pub fn filter_port_indices_into(
    ports: &[ListeningPort],
    query: &str,
    state_filter: PortStateFilter,
    include: impl Fn(&ListeningPort) -> bool,
    matched: &mut Vec<usize>,
) {
    fn contains_folded(haystack: &str, folded: &str) -> bool {
        if haystack.is_ascii() && folded.is_ascii() {
            haystack
                .as_bytes()
                .windows(folded.len())
                .any(|part| part.eq_ignore_ascii_case(folded.as_bytes()))
        } else {
            velt_core::to_lowercase_unicode(haystack).contains(folded)
        }
    }

    fn decimal(mut value: u32, buf: &mut [u8; 10]) -> &str {
        let mut start = buf.len();
        loop {
            start -= 1;
            buf[start] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        std::str::from_utf8(&buf[start..]).expect("decimal digits are UTF-8")
    }

    let query = query.trim();
    let folded = (!query.is_ascii()).then(|| velt_core::to_lowercase_unicode(query));
    let query = folded.as_deref().unwrap_or(query);
    let port_query = query.strip_prefix(':');
    let exact_port = port_query.and_then(|part| part.parse::<u16>().ok());
    let mut port_buf = [0; 10];
    let mut pid_buf = [0; 10];
    matched.clear();
    matched.extend(ports.iter().enumerate().filter_map(|(idx, p)| {
        if !state_filter.matches(p) || !include(p) {
            return None;
        }
        let matches_query = if query.is_empty() {
            true
        } else if let Some(port) = exact_port {
            p.local_port == port
        } else if let Some(prefix) = port_query {
            decimal(p.local_port.into(), &mut port_buf).starts_with(prefix)
        } else {
            let proto = match (p.protocol, p.local_addr.contains(':')) {
                (PortProtocol::Tcp, false) => "tcp",
                (PortProtocol::Tcp, true) => "tcpv6",
                (PortProtocol::Udp, false) => "udp",
                (PortProtocol::Udp, true) => "udpv6",
            };
            decimal(p.local_port.into(), &mut port_buf).contains(query)
                || contains_folded(proto, query)
                || contains_folded(&p.process_name, query)
                || contains_folded(&p.local_addr, query)
                || decimal(p.pid, &mut pid_buf).contains(query)
                || contains_folded(p.state, query)
        };
        matches_query.then_some(idx)
    }));
}
/// Filters `ports` by query, protocol, and state, optionally grouping by application name.
/// When `query` is non-empty in grouped mode, matching groups are automatically expanded.
pub fn build_port_display_items(
    ports: &[ListeningPort],
    query: &str,
    proto_filter: PortProtoFilter,
    state_filter: PortStateFilter,
    group_by_app: bool,
    expanded_groups: &HashSet<String>,
) -> (Vec<PortDisplayItem>, usize) {
    let matched_indices = filter_port_indices(ports, query, proto_filter, state_filter);
    let matched_count = matched_indices.len();
    if !group_by_app {
        let items = matched_indices
            .into_iter()
            .map(PortDisplayItem::Port)
            .collect();
        return (items, matched_count);
    }

    let mut groups: Vec<(String, u32, Vec<usize>, String)> = Vec::new();
    let mut group_map: HashMap<String, usize> = HashMap::new();
    for idx in matched_indices {
        let p = &ports[idx];
        let key = velt_core::to_lowercase_unicode(&p.process_name);
        if let Some(&gi) = group_map.get(&key) {
            groups[gi].2.push(idx);
        } else {
            let gi = groups.len();
            group_map.insert(key.clone(), gi);
            groups.push((p.process_name.clone(), p.pid, vec![idx], key));
        }
    }
    groups.sort_unstable_by(|a, b| a.3.cmp(&b.3).then_with(|| a.1.cmp(&b.1)));

    let force_expand = !query.trim().is_empty();
    let mut items = Vec::with_capacity(groups.len() + matched_count);
    for (process_name, pid, indices, key) in groups {
        let expanded = force_expand || expanded_groups.contains(&key);
        items.push(PortDisplayItem::GroupHeader {
            process_name,
            pid,
            count: indices.len(),
            expanded,
        });
        if expanded {
            for idx in indices {
                items.push(PortDisplayItem::Port(idx));
            }
        }
    }
    (items, matched_count)
}

#[cfg(test)]
mod per_core_tests;
#[cfg(test)]
mod tests;
