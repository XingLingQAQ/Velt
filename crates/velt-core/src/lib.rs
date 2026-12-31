//! Windows system telemetry, process/service/network inspection, and control primitives.
//!
//! Pure backend crate with zero UI or Win32 windowing dependencies; all external
//! kernel/Win32 buffers are bounds-checked and mapped to [`CoreError`].

pub mod autostart_task;
mod cpu;
mod disk;
pub mod disk_info;
mod etw;
mod file_ops;
mod fixed;
mod gpu;
mod history;
mod hotkey;
pub mod i18n;
mod icon;
mod ifeo;
mod lock;
mod memory;
mod native_process;
mod net;
mod nt;
mod peb;
mod persistence;
#[cfg(feature = "plus")]
pub mod plus;
mod ports;
mod process;
mod registry;
mod rules;
mod semantic;
mod service;
mod session;
mod settings;
mod smart;
mod startup;
mod trust;
mod updater;
mod wait_chain;
mod webview;
mod window_ops;

pub use cpu::{CpuSample, CpuSource};
pub use disk_info::{
    DiskCatalog, DiskDetails, DiskFeatures, DiskId, DiskStandard, PcieLink, StorageBus,
    TransferMode, decode_nvme_ver, drive_letter_bit, format_drive_letters,
    parse_disk_instance_number, probe_disk_catalog,
};
pub use fixed::{
    Fixed, write_bytes_mb, write_bytes_unit, write_compact_rate, write_mem_unit, write_rate_mb_s,
    write_rate_unit,
};
pub use history::{
    HISTORY_RETENTION_SECS, HISTORY_SAMPLE_SECS, HistoryPoint, HistoryStore, HistorySummary,
    ONE_DAY_SECS, SEVEN_DAYS_SECS, TopProcessStat, format_filetime_local, format_process_uptime,
    format_unix_local, format_unix_local_hms_into, format_unix_local_into, local_utc_offset_secs,
    now_unix_secs, round_history_percent, summarize_history, top5_from_processes,
};
pub use hotkey::HotkeyConfig;
pub use i18n::{
    Language, LanguageMeta, ResolvedLang, SUPPORTED_LANGUAGES, Strings, apply_language_setting,
    current_lang, detect_system_language, resolve_lang_id, set_current_lang, strings, strings_for,
};
pub use icon::{IconCache, IconPixels, extract_exe_icon};
pub use ifeo::{
    IfeoChangeError, IfeoRegistration, IfeoRemoveOutcome, is_elevated, is_taskmgr_replaced,
    query_elevation, query_taskmgr_replacement, remove_taskmgr_replacement,
    set_taskmgr_replacement, sync_taskmgr_replacement_if_needed,
};
pub use lock::{
    FileLockerInfo, find_file_lockers, find_file_lockers_with_processes, find_lockers_for_paths,
    format_lock_error, normalize_lock_path, parse_lock_paths,
};
pub use memory::{
    MAX_CLEAN_LOG_ENTRIES, MemoryCleanLogEntry, MemoryCleanMode, MemoryCleanReport,
    MemoryCleanTargets, MemoryCompressionStatus, MemoryOverview, clean_system_memory,
    clean_system_memory_with_targets, clean_system_memory_with_targets_status,
    flush_system_file_cache_result, format_freed_bytes, load_clean_history, memory_usage_percent,
    query_memory_overview, save_clean_history, write_freed_bytes,
};
pub use net::flush_dns_cache;
pub use peb::{ProcessEnvInfo, WorkingDirectory, inspect_process_env, inspect_working_directory};
pub use persistence::atomic_write_file;
pub use ports::{ListeningPort, PortProtocol, disconnect_tcp_port_connections};
pub use process::{
    IoPriority, ModuleInfo, PriorityClass, ProcessDetail, ProcessHandleItem, ThreadInfo,
    ThreadState, attach_debugger, attach_debugger_for_instance, default_minidump_path,
    empty_working_set, empty_working_set_for_instance, explorer_pids, format_aedebug_command,
    get_process_io_priority, get_process_memory_priority, inspect_process,
    inspect_process_for_instance, inspect_process_handles, inspect_process_handles_for_instance,
    inspect_process_modules, inspect_process_modules_for_instance, inspect_process_threads,
    inspect_process_threads_for_instance, query_aedebug_command, restart_explorer, resume_process,
    resume_process_for_instance, resume_thread, run_new_task, set_efficiency_mode,
    set_efficiency_mode_for_instance, set_process_affinity, set_process_affinity_for_instance,
    set_process_io_priority, set_process_io_priority_for_instance, set_process_memory_priority,
    set_process_memory_priority_for_instance, set_process_priority,
    set_process_priority_for_instance, suspend_process, suspend_process_for_instance,
    suspend_thread, terminate_process, terminate_process_for_instance, terminate_process_tree,
    trim_current_working_set, verify_process_instance, write_minidump, write_minidump_for_instance,
};
pub use rules::{
    PaletteCommand, RuleAction, RuleAlert, RuleEvaluator, ServiceOp, WatchdogRule,
    allocate_rule_id, load_rules, parse_palette_command, process_name_matches, save_rules,
};
pub use semantic::{
    MAX_SEMANTIC_TAG_CHARS, SemanticTag, SemanticTagCache, SemanticTagKind, SubprocessRole,
    classify_semantic_tag, extract_semantic_tag,
};
pub use service::{
    ServiceInfo, ServiceStartType, ServiceStatus, delete_service, list_services,
    observe_service_start, restart_service, start_service, stop_service,
};
pub use session::{
    SessionState, UserSession, current_session_id, disconnect_session,
    disconnect_session_for_instance, list_user_sessions, logoff_session,
    logoff_session_for_instance,
};
pub use settings::{
    ByteUnit, CloseBehavior, DEFAULT_TAB_MAX, EXTRA_COL_ALL_MASK, EXTRA_COL_ARCH,
    EXTRA_COL_COMMAND_LINE, EXTRA_COL_CONTEXT_SWITCHES, EXTRA_COL_ELEVATED, EXTRA_COL_FILE_VERSION,
    EXTRA_COL_GPU_DEDICATED, EXTRA_COL_GPU_SHARED, EXTRA_COL_HARD_FAULTS,
    EXTRA_COL_KERNEL_USER_CPU, EXTRA_COL_NON_PAGED_POOL, EXTRA_COL_PAGED_POOL,
    EXTRA_COL_POWER_USAGE, EXTRA_COL_RUNTIME, FLOATING_SUPPORTED_METRICS, METRIC_ALL_MASK,
    METRIC_CPU, METRIC_DISK, METRIC_GPU, METRIC_MEM, METRIC_NET, METRIC_NPU, METRIC_TEMP,
    MetricMask, MonitorMetrics, NetSpeedOrder, PillDoubleClickAction, PillSurface,
    SettingsLoadOutcome, TASKBAR_SUPPORTED_METRICS, TaskbarDockSide, TaskbarLayoutMode,
    TrayIconStyle, UpdatePolicy, VeltSettings, WIDGET_METRIC_COUNT, WIDGET_OPACITY_PRESETS,
    WidgetDensity, WidgetMetric, WidgetMetricOrder, app_data_dir, has_unmarked_login_command,
    is_run_at_startup, load_settings, load_settings_checked_from, load_settings_from,
    parse_apps_use_light_theme, parse_settings_json, query_system_dark_mode,
    query_system_taskbar_dark_mode, save_settings, save_settings_to, serialize_settings_json,
    set_run_at_startup, sync_run_at_startup_if_needed,
};
#[cfg(feature = "plus")]
pub use settings::{METRIC_FAN, METRIC_POWER};
/// Returns `true` when compiled with the `plus` edition feature enabled.
#[inline]
pub const fn is_plus_edition() -> bool {
    cfg!(feature = "plus")
}

/// Returns the user-facing application brand name (`"Velt+"` or `"Velt"`).
#[inline]
pub const fn app_brand_name() -> &'static str {
    if cfg!(feature = "plus") {
        "Velt+"
    } else {
        "Velt"
    }
}

pub use smart::{
    DiskBusProtocol, DiskSmartHealth, SmartHealthStatus, parse_physical_drive_index,
    query_disk_smart_health,
};
pub use startup::{
    StartupItem, StartupSource, add_startup_item, format_startup_command,
    is_protected_startup_item, list_startup_items, remove_startup_item, set_startup_enabled,
    startup_name_from_path,
};
pub use trust::{
    SignatureStatus, TrustReport, compute_file_sha256, verify_process_trust, virustotal_file_url,
};
pub use updater::{
    ReleaseEdition, ReleaseInfo, SemVer, check_latest_release, check_latest_release_for,
    download_and_apply_update, is_newer_version, parse_semver, run_update_helper,
    signal_update_ready,
};
pub use wait_chain::{
    WaitChainNode, WaitChainReport, analyze_process_wait_chain, analyze_wait_chain,
};
pub use webview::{
    is_generic_shell_or_launcher, is_webview2_process_name, parse_webview_exe_name,
    parse_webview_user_data_dir, process_group_key, resolve_webview_hosts, same_process_group,
};
pub use window_ops::{
    center_process_window, find_main_window_for_pid, is_window_topmost, toggle_window_topmost,
};

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, ERROR_NOT_FOUND};
use windows::Win32::System::SystemInformation::{
    GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessGroup {
    App,
    Background,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcessCategory {
    App,
    Background,
    Windows,
}

impl ProcessCategory {
    pub const ALL: [Self; 3] = [Self::App, Self::Background, Self::Windows];

    pub const fn index(self) -> usize {
        match self {
            Self::App => 0,
            Self::Background => 1,
            Self::Windows => 2,
        }
    }

    pub fn label(self) -> &'static str {
        let s = &crate::i18n::strings().core;
        match self {
            Self::App => s.cat_app,
            Self::Background => s.cat_background,
            Self::Windows => s.cat_windows,
        }
    }
}

fn is_core_windows_process_name(name: &str) -> bool {
    let base = name
        .strip_suffix(".exe")
        .or_else(|| name.strip_suffix(".EXE"))
        .unwrap_or(name);
    [
        "system",
        "system idle process",
        "secure system",
        "registry",
        "memory compression",
        "smss",
        "csrss",
        "wininit",
        "winlogon",
        "services",
        "lsass",
        "svchost",
        "dwm",
        "fontdrvhost",
        "sihost",
        "taskhostw",
        "runtimebroker",
        "searchhost",
        "shellexperiencehost",
        "startmenuexperiencehost",
        "conhost",
        "ctfmon",
        "audiodg",
        "spoolsv",
        "wmiprvse",
        "msmpeng",
        "applicationframehost",
    ]
    .iter()
    .any(|known| base.eq_ignore_ascii_case(known))
}

fn is_system32_or_syswow64_path(exe_path: &str) -> bool {
    let lower = exe_path.to_ascii_lowercase();
    lower.contains("\\windows\\system32\\") || lower.contains("\\windows\\syswow64\\")
}

/// Classifies a process into `App`, `Background`, or `Windows`.
pub fn classify_process_category(
    pid: u32,
    name: &str,
    exe_path: &str,
    has_visible_window: bool,
) -> ProcessCategory {
    if pid == 0 || pid == 4 || is_core_windows_process_name(name) {
        ProcessCategory::Windows
    } else if has_visible_window {
        ProcessCategory::App
    } else if is_system32_or_syswow64_path(exe_path) {
        ProcessCategory::Windows
    } else {
        ProcessCategory::Background
    }
}

/// A PID paired with its Windows creation time; never identifies a replacement process.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProcessKey {
    pub pid: u32,
    pub create_time: u64,
}

impl ProcessKey {
    pub const fn new(pid: u32, create_time: i64) -> Self {
        Self {
            pid,
            create_time: create_time as u64,
        }
    }
}

impl From<&ProcessSample> for ProcessKey {
    fn from(process: &ProcessSample) -> Self {
        Self::new(process.pid, process.create_time)
    }
}

#[derive(Debug, Clone)]
pub struct ProcessSample {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub group: ProcessGroup,
    pub cpu_percent: f32,
    pub private_working_set: u64,
    pub working_set_size: u64,
    /// Per-process read/write rate; interpret using the owning snapshot's process I/O source.
    pub disk_bytes_per_sec: u64,
    pub net_bps: u64,
    pub threads: u32,
    pub handles: u32,
    pub priority_base: i32,
    pub is_suspended: bool,
    pub session_id: u32,
    pub commit_bytes: u64,
    pub kernel_percent: f32,
    pub user_percent: f32,
    pub read_total_bytes: u64,
    pub write_total_bytes: u64,
    pub create_time: i64,
    pub exe_path: Arc<str>,
    pub file_description: Arc<str>,
    pub window_title: String,
    pub subprocess_role: Option<SubprocessRole>,
    pub semantic_tag: SemanticTag,
    pub user: Arc<str>,
    pub arch: String,
    pub integrity: String,
    pub is_efficiency_mode: bool,
    pub is_hung: bool,
    pub has_visible_window: bool,
    pub category: ProcessCategory,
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
}

impl ProcessSample {
    /// Canonical grouping key; splits attributed WebView2 processes by host app.
    pub fn group_key(&self) -> String {
        webview::process_group_key(&self.name, &self.webview_host_name)
    }

    /// Executable path to use for icon loading (host app icon for attributed WebView2).
    pub fn icon_exe_path(&self) -> &str {
        if !self.webview_host_exe_path.is_empty() {
            self.webview_host_exe_path.as_ref()
        } else {
            self.exe_path.as_ref()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GpuAdapterSample {
    pub luid: u64,
    pub name: String,
    pub vendor_id: u32,
    pub pci_bus: Option<u32>,
    pub pci_device: Option<u32>,
    pub pci_function: Option<u32>,
    pub utilization_percent: f32,
    pub vram_used_bytes: u64,
    pub vram_total_bytes: u64,
    pub shared_vram_used_bytes: u64,
    pub shared_vram_total_bytes: u64,
    pub engine_3d: f32,
    pub engine_copy: f32,
    pub engine_video_encode: f32,
    pub engine_video_decode: f32,
    pub temp_celsius: Option<u32>,
    pub power_watts: Option<f32>,
    pub core_clock_mhz: Option<u32>,
    pub memory_clock_mhz: Option<u32>,
    pub power_limit_watts: Option<f32>,
    pub max_temp_celsius: Option<u32>,
    pub max_core_clock_mhz: Option<u32>,
    pub driver_version: Option<String>,
    pub driver_date: Option<String>,
    pub directx_version: Option<String>,
    pub engine_count: u16,
}

/// A process's utilization of one physical GPU engine, before busiest-engine reduction.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GpuProcessEngine {
    pub pid: u32,
    pub luid: u64,
    pub physical: u32,
    pub engine: u32,
    pub utilization_percent: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NpuAdapterSample {
    pub luid: u64,
    pub name: String,
    pub vendor_id: u32,
    pub utilization_percent: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DiskSample {
    pub instance: String,
    pub device_number: Option<u32>,
    /// Bitmask of mounted uppercase drive letters (`A` = bit 0 .. `Z` = bit 25).
    pub drive_letters: u32,
    pub active_available: bool,
    pub throughput_available: bool,
    pub active_percent: f32,
    pub read_bytes_per_sec: u64,
    pub write_bytes_per_sec: u64,
    pub queue_length: Option<f64>,
    pub avg_latency_ms: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkAdapterSample {
    pub luid: u64,
    pub name: String,
    pub description: String,
    pub is_hardware: bool,
    /// Selected by the current default route, independently of the viewed adapter.
    pub is_default_egress: bool,
    pub rx_bytes_per_sec: u64,
    pub tx_bytes_per_sec: u64,
    pub link_speed_bps: u64,
}

/// Availability of an optional subsystem. No request or a missing rate
/// baseline must not be reported as a successful measurement of zero.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SampleStatus {
    #[default]
    NotRequested,
    Ready,
    Unavailable,
}

/// Availability of the requested network series, independent of other NICs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkAvailability {
    Ready,
    WarmingUp,
    Disconnected,
    Unavailable,
}

/// The observation behind per-process read/write throughput. It never describes
/// the independent physical-disk counters in the same snapshot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ProcessIoSource {
    #[default]
    Unknown,
    PhysicalDisk,
    /// NT process transfer counters also include non-disk I/O (e.g. pipes).
    ProcessTransfers,
}

impl ProcessIoSource {
    /// Compact label for process tables and charts.
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "I/O",
            Self::PhysicalDisk => i18n::choose("磁盘", "Disk"),
            Self::ProcessTransfers => i18n::choose("进程 I/O", "Process I/O"),
        }
    }

    /// Scope shown when a rate is copied or exported with no surrounding UI.
    pub fn description(self) -> &'static str {
        match self {
            Self::Unknown => i18n::choose("来源未记录", "Source not recorded"),
            Self::PhysicalDisk => i18n::choose("物理磁盘（ETW）", "Physical disk (ETW)"),
            Self::ProcessTransfers => i18n::choose(
                "进程 I/O（含非磁盘读写）",
                "Process I/O (includes non-disk transfers)",
            ),
        }
    }
}

fn collect_optional<T, E>(
    requested: bool,
    fetch: impl FnOnce() -> Result<Vec<T>, E>,
) -> (Vec<T>, SampleStatus) {
    if !requested {
        return (Vec::new(), SampleStatus::NotRequested);
    }
    match fetch() {
        Ok(items) => (items, SampleStatus::Ready),
        Err(_) => (Vec::new(), SampleStatus::Unavailable),
    }
}

/// Per-process network attribution is independent of the selected adapter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ProcessNetSource {
    #[default]
    Unknown,
    Etw,
    TcpOnly,
}
impl ProcessNetSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::TcpOnly => i18n::choose("仅 TCP", "TCP only"),
            _ => i18n::choose("网络", "Network"),
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Etw => "TCP + UDP (ETW)",
            Self::TcpOnly => "TCP (EStats)",
            Self::Unknown => i18n::choose("来源未记录", "Source not recorded"),
        }
    }
}

/// Whether a rate can be used, including a measured zero. Partial observations
/// are lower bounds and must not be interpreted as exact totals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RateStatus {
    #[default]
    Ready,
    Pending,
    Unavailable,
    Partial,
}
impl RateStatus {
    pub fn measured(self) -> bool {
        matches!(self, Self::Ready | Self::Partial)
    }
    pub fn merge(self, other: Self) -> Self {
        if self == other {
            self
        } else if self.measured() || other.measured() {
            Self::Partial
        } else {
            Self::Unavailable
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Ready => i18n::choose("已测量", "Measured"),
            Self::Pending => i18n::strings().ui_performance.pending_sample,
            Self::Unavailable => i18n::strings().ui_performance.unavailable,
            Self::Partial => i18n::choose("部分数据", "Partial"),
        }
    }
    pub fn format_percent(self, buf: &mut String, value: f32) -> &str {
        use std::fmt::Write as _;
        buf.clear();
        match self {
            Self::Pending => return self.label(),
            Self::Unavailable => return "—",
            Self::Partial if value <= 0.0 => return self.label(),
            Self::Partial => buf.push('≥'),
            Self::Ready => (),
        }
        let _ = write!(buf, "{value:.1}%");
        buf
    }
    pub fn format_rate(self, buf: &mut String, bytes: u64, unit: ByteUnit) -> &str {
        buf.clear();
        match self {
            Self::Pending => return self.label(),
            Self::Unavailable => return "—",
            Self::Partial if bytes == 0 => return self.label(),
            Self::Partial => buf.push('≥'),
            Self::Ready => (),
        }
        write_rate_unit(buf, bytes, unit);
        buf
    }
}

/// Minimum elapsed sampling window (seconds) accepted for delta-based rate calculations.
pub(crate) const MIN_RATE_DT_SECS: f64 = 0.05;

#[derive(Debug, Clone, Default)]
pub struct SystemSummary {
    /// Source of this frame's process rates. Some process instances can still be warming up.
    pub process_io_source: ProcessIoSource,
    /// Enumeration status only. Use network_rates() for the selected series.
    pub network_status: SampleStatus,
    /// Interfaces seen this frame, without two adjacent comparable observations.
    pub net_pending_luids: Vec<u64>,
    /// A CPU time delta could not be measured, independently of other metrics.
    pub cpu_pending: bool,
    /// Counter backend that produced `total_cpu_percent`.
    pub cpu_source: CpuSource,
    /// GPU/NPU PDH sample was not ready or failed on this tick (previous valid values held if any).
    pub gpu_pending: bool,
    /// Observed zero is different from no PDH engine instance for this PID.
    pub gpu_idle_pids: HashSet<u32>,
    pub port_status: SampleStatus,
    /// PID-only deltas have no safe baseline for these process instances.
    pub pid_rates_pending: Vec<ProcessKey>,
    pub total_cpu_percent: f32,
    /// Time-basis total CPU utilization (`% Processor Time` or NT fallback), matching
    /// per-process and kernel CPU basis even when `total_cpu_percent` uses `% Processor Utility`.
    pub cpu_time_percent: Option<f32>,
    pub memory_used_bytes: u64,
    pub memory_total_bytes: u64,
    pub memory_committed_bytes: u64,
    pub memory_commit_limit_bytes: u64,
    pub memory_compressed_bytes: Option<u64>,
    pub memory_compression_status: MemoryCompressionStatus,
    pub disk_active_available: bool,
    pub disk_throughput_available: bool,
    /// Arithmetic mean of valid physical disks' active % (aligns with Task Manager Processes tab).
    pub disk_active_percent: f32,
    /// Maximum active % across valid physical disks (busiest single disk).
    pub disk_max_active_percent: f32,
    pub disk_total_bytes_per_sec: u64,
    pub disks: Vec<DiskSample>,
    pub disk_catalog: Option<Arc<DiskCatalog>>,
    pub net_rx_bytes_per_sec: u64,
    pub net_tx_bytes_per_sec: u64,
    pub cpu_name: String,
    pub cpu_mhz: u32,
    /// True when `cpu_mhz` came from a valid live `% Processor Performance` reading;
    /// false when it is the static registry base clock or unavailable.
    pub cpu_mhz_is_live: bool,
    pub net_adapter_name: String,
    pub net_adapters: Vec<NetworkAdapterSample>,
    pub active_net_adapter_luid: Option<u64>,
    pub net_link_speed_bps: u64,
    pub process_net_source: ProcessNetSource,
    pub process_net_status: RateStatus,
    /// PID exceptions apply to this snapshot only. Instance continuity is checked first.
    pub process_net_exceptions: HashMap<u32, RateStatus>,
    pub process_net_access_denied: bool,
    /// Per-process network fallback (TCP EStats) is priming a fresh baseline on this tick.
    pub process_net_pending: bool,
    pub process_count: u32,
    pub thread_count: u32,
    pub handle_count: u32,
    pub logical_cpus: u32,
    pub per_core_cpu: Vec<f32>,
    pub gpu_name: String,
    pub gpu_vram_total_bytes: u64,
    pub gpu_vram_used_bytes: u64,
    pub gpu_shared_vram_used_bytes: u64,
    pub gpu_utilization_percent: f32,
    pub gpus: Vec<GpuAdapterSample>,
    pub gpu_process_engines: Vec<GpuProcessEngine>,
    pub npus: Vec<NpuAdapterSample>,
    pub self_private_bytes: u64,
    pub uptime_secs: u64,
    pub telemetry_pending: bool,
}

impl SystemSummary {
    pub fn process_rates_pending(&self, key: ProcessKey) -> bool {
        self.telemetry_pending || self.pid_rates_pending.contains(&key)
    }

    pub fn net_status_for(&self, key: ProcessKey) -> RateStatus {
        if self.process_rates_pending(key) || self.process_net_pending {
            return RateStatus::Pending;
        }
        self.process_net_exceptions
            .get(&key.pid)
            .copied()
            .unwrap_or(self.process_net_status)
    }

    pub fn gpu_status_for(&self, p: &ProcessSample) -> RateStatus {
        if self.process_rates_pending(p.into()) || self.gpu_pending {
            RateStatus::Pending
        } else if p.gpu_percent.is_finite()
            && (p.gpu_percent > 0.0 || self.gpu_idle_pids.contains(&p.pid))
        {
            RateStatus::Ready
        } else {
            RateStatus::Unavailable
        }
    }

    pub fn widget_gpu_rate(&self) -> Option<f32> {
        (!self.telemetry_pending
            && !self.gpu_pending
            && !self.gpu_name.is_empty()
            && self.gpu_utilization_percent.is_finite())
        .then_some(self.gpu_utilization_percent)
    }

    pub fn widget_disk_rate(&self) -> Option<f32> {
        (!self.telemetry_pending
            && self.disk_active_available
            && self.disk_active_percent.is_finite())
        .then_some(self.disk_active_percent)
    }

    pub fn cpu_rate(&self) -> Option<f32> {
        (!self.telemetry_pending && !self.cpu_pending && self.total_cpu_percent.is_finite())
            .then_some(self.total_cpu_percent)
    }

    /// Time-basis total CPU utilization (`% Processor Time` or NT fallback).
    /// Returns `None` when absent rather than silently substituting Utility.
    pub fn cpu_time_rate(&self) -> Option<f32> {
        if self.telemetry_pending || self.cpu_pending {
            return None;
        }
        self.cpu_time_percent.filter(|v| v.is_finite())
    }

    pub fn network_availability_for(&self, luid: Option<u64>) -> NetworkAvailability {
        use NetworkAvailability::*;
        if self.telemetry_pending || self.network_status == SampleStatus::NotRequested {
            return WarmingUp;
        }
        if self.network_status == SampleStatus::Unavailable {
            return Unavailable;
        }
        if let Some(id) = luid {
            if !self.net_adapters.iter().any(|a| a.luid == id) {
                return Disconnected;
            }
            if self.net_pending_luids.contains(&id) {
                return WarmingUp;
            }
        } else if !self.net_pending_luids.is_empty() {
            // Mirror the hardware-first eligibility in select_network_summary.
            let hardware = self.net_adapters.iter().any(|a| a.is_hardware);
            if self
                .net_adapters
                .iter()
                .any(|a| (!hardware || a.is_hardware) && self.net_pending_luids.contains(&a.luid))
            {
                return WarmingUp;
            }
        }
        Ready
    }

    pub fn network_availability(&self) -> NetworkAvailability {
        self.network_availability_for(self.active_net_adapter_luid)
    }

    /// The network source is independent of both CPU availability and an idle NIC.
    pub fn network_rates(&self) -> Option<(u64, u64)> {
        (self.network_availability() == NetworkAvailability::Ready)
            .then_some((self.net_rx_bytes_per_sec, self.net_tx_bytes_per_sec))
    }

    pub fn history_network_kbps(&self) -> Option<u32> {
        self.network_rates()
            .map(|(rx, tx)| (rx.saturating_add(tx) / 1024).min(u64::from(u32::MAX)) as u32)
    }
}

#[derive(Debug, Clone)]
pub struct SystemSnapshot {
    pub timestamp_ms: u64,
    pub summary: SystemSummary,
    pub processes: Vec<ProcessSample>,
    pub ports: Vec<ListeningPort>,
}

#[derive(Debug)]
pub enum CoreError {
    Win32(u32),
    NtStatus(i32),
    AccessDenied,
    NotFound,
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Win32(code) => write!(f, "Windows error {code}"),
            Self::NtStatus(status) => write!(f, "NTSTATUS 0x{:08X}", *status as u32),
            Self::AccessDenied => f.write_str("Access denied"),
            Self::NotFound => f.write_str("Process not found"),
        }
    }
}

impl std::error::Error for CoreError {}

fn win32_error(error: windows::core::Error) -> CoreError {
    let code = error.code().0 as u32 & 0xffff;
    match code {
        code if code == ERROR_ACCESS_DENIED.0 => CoreError::AccessDenied,
        code if code == ERROR_INVALID_PARAMETER.0 || code == ERROR_NOT_FOUND.0 => {
            CoreError::NotFound
        }
        code => CoreError::Win32(code),
    }
}

#[derive(Clone, Copy)]
struct ProcessCounters {
    create_time: i64,
    kernel_time: u64,
    user_time: u64,
    read_bytes: u64,
    write_bytes: u64,
}

fn retry_due(deadline: Option<&u64>, now: u64) -> bool {
    deadline.is_none_or(|until| *until <= now)
}

impl ProcessCounters {
    fn continuous_with(&self, previous: Option<&Self>) -> bool {
        previous.is_some_and(|prev| prev.create_time == self.create_time)
    }

    fn rates(
        &self,
        previous: Option<&Self>,
        elapsed_secs: f64,
        logical_cpus: u32,
    ) -> (f32, f32, f32, u64) {
        let Some(previous) = previous.filter(|p| p.create_time == self.create_time) else {
            return (0.0, 0.0, 0.0, 0);
        };
        if !elapsed_secs.is_finite() || elapsed_secs < MIN_RATE_DT_SECS {
            return (0.0, 0.0, 0.0, 0);
        }
        let denom = elapsed_secs * 100_000.0 * logical_cpus as f64;
        let kernel_delta = self.kernel_time.saturating_sub(previous.kernel_time);
        let user_delta = self.user_time.saturating_sub(previous.user_time);
        let kernel_pct = (kernel_delta as f64 / denom).clamp(0.0, 100.0) as f32;
        let user_pct = (user_delta as f64 / denom).clamp(0.0, 100.0) as f32;
        let cpu_pct =
            ((kernel_delta.saturating_add(user_delta)) as f64 / denom).clamp(0.0, 100.0) as f32;
        let io_bytes = self.read_bytes.saturating_sub(previous.read_bytes) as u128
            + self.write_bytes.saturating_sub(previous.write_bytes) as u128;
        (
            cpu_pct,
            kernel_pct,
            user_pct,
            (io_bytes as f64 / elapsed_secs) as u64,
        )
    }
}

#[derive(Clone, Default)]
struct CachedGpuSummary {
    utilization_percent: f32,
    dedicated_vram_used_bytes: u64,
    shared_vram_used_bytes: u64,
    adapters: Vec<GpuAdapterSample>,
    npus: Vec<NpuAdapterSample>,
}

pub(crate) fn disk_active_available(disks: &[DiskSample]) -> bool {
    disks.iter().any(|d| d.active_available)
}

#[allow(clippy::type_complexity)]
fn resolve_gpu_summary(
    last_valid_gpu: &mut Option<CachedGpuSummary>,
    gpu_sample: gpu::GpuSample,
) -> (
    f32,
    u64,
    u64,
    Vec<GpuAdapterSample>,
    Vec<GpuProcessEngine>,
    Vec<NpuAdapterSample>,
) {
    if !gpu_sample.pending {
        *last_valid_gpu = Some(CachedGpuSummary {
            utilization_percent: gpu_sample.utilization_percent,
            dedicated_vram_used_bytes: gpu_sample.dedicated_vram_used_bytes,
            shared_vram_used_bytes: gpu_sample.shared_vram_used_bytes,
            adapters: gpu_sample.adapters.clone(),
            npus: gpu_sample.npus.clone(),
        });
        (
            gpu_sample.utilization_percent,
            gpu_sample.dedicated_vram_used_bytes,
            gpu_sample.shared_vram_used_bytes,
            gpu_sample.adapters,
            gpu_sample.process_engines,
            gpu_sample.npus,
        )
    } else if let Some(cached) = last_valid_gpu.as_ref() {
        // Keep adapter-level summary across pending ticks, but never carry stale
        // per-PID engine rows that could be misattributed on PID reuse.
        (
            cached.utilization_percent,
            cached.dedicated_vram_used_bytes,
            cached.shared_vram_used_bytes,
            cached.adapters.clone(),
            Vec::new(),
            cached.npus.clone(),
        )
    } else {
        (0.0, 0, 0, Vec::new(), Vec::new(), Vec::new())
    }
}

/// Stateful system telemetry collector that reuses its NT/IP Helper scratch buffers across ticks.
pub struct SystemCollector {
    buffer: Vec<u8>,
    port_buffer: Vec<u8>,
    previous: HashMap<u32, ProcessCounters>,
    current: HashMap<u32, ProcessCounters>,
    meta_cache: HashMap<(u32, i64), process::ProcessMeta>,
    desc_cache: HashMap<Arc<str>, Arc<str>>,
    sid_cache: HashMap<Vec<u8>, Arc<str>>,
    user_cache: HashSet<Arc<str>>,
    cmd_cache: HashMap<(u32, i64), Arc<str>>,
    retry_meta: HashMap<(u32, i64), u64>,
    retry_cmd: HashMap<(u32, i64), u64>,
    ver_cache: HashMap<Arc<str>, Arc<str>>,
    empty_str: Arc<str>,
    extra_cols_mask: u32,
    last_sample: Option<Instant>,
    last_net_sample: Option<Instant>,
    last_etw_sample: Option<Instant>,
    last_net_tracker_sample: Option<Instant>,
    logical_cpus: u32,
    cpu_name: String,
    cpu_mhz: u32,
    previous_cores: Vec<nt::CorePerfCounters>,
    cpu: Option<cpu::CpuCollector>,
    cpu_use_utility: bool,
    disk: Option<disk::DiskCollector>,
    disk_catalog: Option<Arc<DiskCatalog>>,
    last_disk_catalog_probe: Option<Instant>,
    gpu: Option<gpu::GpuCollector>,
    last_valid_gpu: Option<CachedGpuSummary>,
    previous_net_adapters: HashMap<u64, net::NetworkCounters>,
    selected_net_adapter: Option<u64>,
    net_tracker: net::ProcessNetTracker,
    etw: Option<etw::EtwCollector>,
    telemetry_ready: bool,
    stop_flag: Arc<AtomicBool>,
}

impl SystemCollector {
    pub fn new() -> Result<Self, CoreError> {
        let mut collector = Self::new_fast()?;
        collector.init_telemetry();
        Ok(collector)
    }

    pub fn new_fast() -> Result<Self, CoreError> {
        // SAFETY: ALL_PROCESSOR_GROUPS requests the system-wide active processor count.
        let logical_cpus = unsafe {
            windows::Win32::System::Threading::GetActiveProcessorCount(
                windows::Win32::System::Threading::ALL_PROCESSOR_GROUPS,
            )
        }
        .max(1);
        let (cpu_name, cpu_mhz) = cpu::read_info();
        Ok(Self {
            buffer: vec![0; 64 * 1024],
            port_buffer: Vec::new(),
            previous: HashMap::new(),
            current: HashMap::new(),
            meta_cache: HashMap::new(),
            desc_cache: HashMap::new(),
            sid_cache: HashMap::new(),
            user_cache: HashSet::new(),
            cmd_cache: HashMap::new(),
            retry_meta: HashMap::new(),
            retry_cmd: HashMap::new(),
            ver_cache: HashMap::new(),
            empty_str: Arc::from(""),
            extra_cols_mask: 0,
            last_sample: None,
            last_net_sample: None,
            last_etw_sample: None,
            last_net_tracker_sample: None,
            logical_cpus,
            cpu_name,
            cpu_mhz,
            previous_cores: Vec::new(),
            cpu: None,
            cpu_use_utility: false,
            disk: None,
            disk_catalog: None,
            last_disk_catalog_probe: None,
            gpu: None,
            last_valid_gpu: None,
            previous_net_adapters: HashMap::new(),
            selected_net_adapter: None,
            net_tracker: net::ProcessNetTracker::default(),
            etw: None,
            telemetry_ready: false,
            stop_flag: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Requests cooperative shutdown only; no native call is force-cancelled.
    pub fn set_stop_flag(&mut self, flag: Arc<AtomicBool>) {
        self.stop_flag = flag;
    }

    fn checkpoint(&self) -> Result<(), CoreError> {
        Self::check_stop(&self.stop_flag)
    }

    fn check_stop(flag: &AtomicBool) -> Result<(), CoreError> {
        if flag.load(Ordering::Acquire) {
            return Err(CoreError::Win32(
                windows::Win32::Foundation::ERROR_CANCELLED.0,
            ));
        }
        Ok(())
    }

    pub fn init_telemetry(&mut self) {
        if self.telemetry_ready || self.checkpoint().is_err() {
            return;
        }
        let mut cpu = cpu::CpuCollector::new();
        cpu.set_use_utility(self.cpu_use_utility);
        self.cpu = Some(cpu);
        if self.checkpoint().is_err() {
            return;
        }
        self.disk = Some(disk::DiskCollector::new());
        if self.checkpoint().is_err() {
            return;
        }
        self.disk_catalog = Some(Arc::new(disk_info::probe_disk_catalog()));
        self.last_disk_catalog_probe = Some(Instant::now());
        if self.checkpoint().is_err() {
            return;
        }
        self.gpu = Some(gpu::GpuCollector::new());
        if self.checkpoint().is_err() {
            return;
        }
        self.etw = etw::EtwCollector::try_start();
        self.telemetry_ready = true;
    }

    pub fn set_net_adapter(&mut self, luid: Option<u64>) {
        self.selected_net_adapter = luid;
    }

    pub fn set_cpu_use_utility(&mut self, use_utility: bool) {
        self.cpu_use_utility = use_utility;
        if let Some(cpu) = &mut self.cpu {
            cpu.set_use_utility(use_utility);
        }
    }

    pub fn set_extra_cols_mask(&mut self, mask: u32) {
        let masked = mask & EXTRA_COL_ALL_MASK;
        if (masked & EXTRA_COL_COMMAND_LINE) == 0 {
            self.cmd_cache.clear();
            self.retry_cmd.clear();
        }
        if (masked & EXTRA_COL_FILE_VERSION) == 0 && !self.ver_cache.is_empty() {
            self.ver_cache.clear();
            self.ver_cache.shrink_to_fit();
        }
        self.extra_cols_mask = masked;
    }

    pub fn collect_fast_initial(&mut self) -> Result<SystemSnapshot, CoreError> {
        self.checkpoint()?;
        let length = nt::query_processes(&mut self.buffer)?;
        let sampled_at = Instant::now();
        // SAFETY: GetTickCount64 has no pointer arguments or preconditions.
        let timestamp_ms = unsafe { GetTickCount64() };
        let mut memory = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: memory is initialized and dwLength matches its layout.
        unsafe { GlobalMemoryStatusEx(&mut memory) }.map_err(win32_error)?;
        let records = nt::parse_processes(&self.buffer[..length])?;
        nt::shrink_process_buffer(&mut self.buffer, length);

        let overview = memory::query_memory_overview();
        let mut summary = SystemSummary {
            memory_used_bytes: memory.ullTotalPhys.saturating_sub(memory.ullAvailPhys),
            memory_total_bytes: memory.ullTotalPhys,
            memory_committed_bytes: overview.commit_total_bytes,
            memory_commit_limit_bytes: overview.commit_limit_bytes,
            process_count: records.len() as u32,
            logical_cpus: self.logical_cpus,
            cpu_name: self.cpu_name.clone(),
            cpu_mhz: self.cpu_mhz,
            uptime_secs: timestamp_ms / 1000,
            telemetry_pending: true,
            ..Default::default()
        };
        self.current.clear();
        self.checkpoint()?;
        let mut window_info = process::collect_window_info();
        let mut processes = Vec::with_capacity(records.len());
        for (mut process, counters) in records {
            self.checkpoint()?;
            if process.pid > 4 {
                process.has_visible_window = window_info.visible_pids.contains(&process.pid);
                if let Some((title, hung)) = window_info.titles.remove(&process.pid) {
                    process.window_title = title;
                    process.is_hung = hung;
                }
            } else {
                process.semantic_tag = semantic::classify_semantic_tag(&process.name, None, None);
                process.user = "SYSTEM".into();
                process.integrity = crate::i18n::strings().core.integrity_system.to_owned();
            }
            process.category = classify_process_category(
                process.pid,
                &process.name,
                &process.exe_path,
                process.has_visible_window,
            );
            summary.thread_count = summary.thread_count.saturating_add(process.threads);
            summary.handle_count = summary.handle_count.saturating_add(process.handles);
            if process.pid == std::process::id() {
                summary.self_private_bytes = process.private_working_set;
            }
            self.current.insert(process.pid, counters);
            process.name.shrink_to_fit();
            process.window_title.shrink_to_fit();
            processes.push(process);
        }
        webview::resolve_webview_hosts(&mut processes);
        let (compressed_bytes, compression_status) = collect_memory_compression(&processes);
        summary.memory_compressed_bytes = compressed_bytes;
        summary.memory_compression_status = compression_status;
        std::mem::swap(&mut self.previous, &mut self.current);
        self.last_sample = Some(sampled_at);
        Ok(SystemSnapshot {
            timestamp_ms,
            summary,
            processes,
            ports: Vec::new(),
        })
    }

    pub fn collect(&mut self) -> Result<SystemSnapshot, CoreError> {
        self.collect_with_options(true, None, ports::collect)
    }

    pub fn collect_with_ports(&mut self, include_ports: bool) -> Result<SystemSnapshot, CoreError> {
        self.collect_with_options(include_ports, None, ports::collect)
    }

    pub fn collect_with_ports_batched(
        &mut self,
        include_ports: bool,
        meta_batch_limit: Option<usize>,
    ) -> Result<SystemSnapshot, CoreError> {
        self.collect_with_options(include_ports, meta_batch_limit, ports::collect)
    }

    fn collect_with_options(
        &mut self,
        include_ports: bool,
        meta_batch_limit: Option<usize>,
        collect_ports: impl FnOnce(
            &mut Vec<u8>,
            &[ProcessSample],
        ) -> Result<Vec<ListeningPort>, CoreError>,
    ) -> Result<SystemSnapshot, CoreError> {
        self.init_telemetry();
        self.checkpoint()?;
        if !include_ports {
            self.port_buffer = Vec::new();
        }
        let length = nt::query_processes(&mut self.buffer)?;
        let sampled_at = Instant::now();
        // SAFETY: GetTickCount64 has no pointer arguments or preconditions.
        let timestamp_ms = unsafe { GetTickCount64() };
        let mut memory = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: memory is initialized and dwLength matches its layout.
        unsafe { GlobalMemoryStatusEx(&mut memory) }.map_err(win32_error)?;
        let collect_ctx_switches = (self.extra_cols_mask & EXTRA_COL_CONTEXT_SWITCHES) != 0;
        let records =
            nt::parse_processes_with_options(&self.buffer[..length], collect_ctx_switches)?;
        nt::shrink_process_buffer(&mut self.buffer, length);
        let elapsed_secs = self
            .last_sample
            .map_or(0.0, |last| sampled_at.duration_since(last).as_secs_f64());
        self.checkpoint()?;
        let (raw_adapters, network_status) = collect_optional(true, net::collect_adapters);
        let net_sampled_at = Instant::now();
        let net_elapsed_secs = self.last_net_sample.map_or(0.0, |last| {
            net_sampled_at.duration_since(last).as_secs_f64()
        });
        self.last_net_sample = Some(net_sampled_at);
        let AdapterFrame {
            net_adapters,
            next_net_adapters,
            net_pending_luids,
        } = sample_network(raw_adapters, &self.previous_net_adapters, net_elapsed_secs);
        let (net_rx_bytes_per_sec, net_tx_bytes_per_sec, net_adapter_name, net_link_speed_bps) =
            select_network_summary(&net_adapters, self.selected_net_adapter);
        self.checkpoint()?;
        let curr_cores = nt::query_core_counters(self.logical_cpus);
        let fallback_cpu = nt::compute_total_cpu(&self.previous_cores, &curr_cores);
        let per_core_cpu = fallback_cpu
            .map(|_| nt::compute_per_core_cpu(&self.previous_cores, &curr_cores))
            .unwrap_or_default();
        self.previous_cores = curr_cores;
        let cpu_sample = self.cpu.as_mut().map_or_else(
            || CpuSample {
                held: false,
                percent: fallback_cpu,
                time_percent: fallback_cpu,
                live_mhz: self.cpu_mhz,
                cpu_mhz_is_live: false,
                source: if fallback_cpu.is_some() {
                    CpuSource::NtFallback
                } else {
                    CpuSource::Pending
                },
            },
            |c| c.sample(self.cpu_mhz, fallback_cpu),
        );
        let refresh_catalog = self
            .last_disk_catalog_probe
            .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(60));
        if refresh_catalog {
            self.disk_catalog = Some(Arc::new(disk_info::probe_disk_catalog()));
            self.last_disk_catalog_probe = Some(Instant::now());
        }
        let disk_catalog_ref = self.disk_catalog.as_deref();
        let (disk_active_percent, disk_max_active_percent, disks) = self
            .disk
            .as_mut()
            .map_or((0.0, 0.0, Vec::new()), |d| d.sample_disks(disk_catalog_ref));
        let disk_total_bytes_per_sec = disks.iter().fold(0_u64, |acc, d| {
            acc.saturating_add(d.read_bytes_per_sec.saturating_add(d.write_bytes_per_sec))
        });
        let need_dedicated = self.extra_cols_mask & EXTRA_COL_GPU_DEDICATED != 0;
        let need_shared = self.extra_cols_mask & EXTRA_COL_GPU_SHARED != 0;
        self.checkpoint()?;
        let mut gpu_sample = self.gpu.as_mut().map_or_else(Default::default, |g| {
            g.sample_with_pid_vram(need_dedicated, need_shared)
        });
        let gpu_pending = gpu_sample.pending;
        let gpu_per_pid = if gpu_pending {
            HashMap::new()
        } else {
            std::mem::take(&mut gpu_sample.per_pid)
        };
        let gpu_per_pid_dedicated = if gpu_pending {
            HashMap::new()
        } else {
            std::mem::take(&mut gpu_sample.per_pid_dedicated)
        };
        let gpu_per_pid_shared = if gpu_pending {
            HashMap::new()
        } else {
            std::mem::take(&mut gpu_sample.per_pid_shared)
        };
        let (
            gpu_utilization_percent,
            gpu_vram_used_bytes,
            gpu_shared_vram_used_bytes,
            gpus,
            gpu_process_engines,
            npus,
        ) = resolve_gpu_summary(&mut self.last_valid_gpu, gpu_sample);
        self.checkpoint()?;
        let etw_rates = self.etw.as_ref().filter(|e| e.is_active()).map(|e| {
            let etw_sampled_at = Instant::now();
            let etw_elapsed_secs = self.last_etw_sample.map_or(0.0, |last| {
                etw_sampled_at.duration_since(last).as_secs_f64()
            });
            self.last_etw_sample = Some(etw_sampled_at);
            e.take_rates(etw_elapsed_secs)
        });
        let process_io_source = process_io_source(etw_rates.as_ref());
        let etw_net_valid = etw_rates.as_ref().is_some_and(|r| r.net_valid);
        let net_per_pid = step_process_net_fallback(
            etw_net_valid,
            &mut self.net_tracker,
            &mut self.last_net_tracker_sample,
            Instant::now(),
            net::ProcessNetTracker::sample,
        );
        let overview = memory::query_memory_overview();
        let process_net_access_denied = net_per_pid.as_ref().is_some_and(|s| s.access_denied);
        let process_net_pending = net_per_pid.as_ref().is_some_and(|s| s.pending);
        let mut summary = SystemSummary {
            process_io_source,
            cpu_pending: cpu_sample.held || cpu_sample.percent.is_none(),
            cpu_source: cpu_sample.source,
            gpu_pending,
            gpu_idle_pids: HashSet::new(),
            total_cpu_percent: cpu_sample.percent.unwrap_or_default(),
            cpu_time_percent: cpu_sample.time_percent,
            network_status,
            net_pending_luids,
            process_net_source: if etw_net_valid {
                ProcessNetSource::Etw
            } else {
                ProcessNetSource::TcpOnly
            },
            process_net_status: net_per_pid.as_ref().map_or(RateStatus::Ready, |s| s.status),
            process_net_exceptions: net_per_pid
                .as_ref()
                .map(|s| s.exceptions.clone())
                .unwrap_or_default(),
            process_net_access_denied,
            process_net_pending,
            disk_active_available: disk_active_available(&disks),
            disk_throughput_available: !disks.is_empty()
                && disks.iter().all(|d| d.throughput_available),
            memory_used_bytes: memory.ullTotalPhys.saturating_sub(memory.ullAvailPhys),
            memory_total_bytes: memory.ullTotalPhys,
            memory_committed_bytes: overview.commit_total_bytes,
            memory_commit_limit_bytes: overview.commit_limit_bytes,
            disk_active_percent,
            disk_max_active_percent,
            disk_total_bytes_per_sec,
            disks,
            disk_catalog: self.disk_catalog.clone(),
            net_rx_bytes_per_sec,
            net_tx_bytes_per_sec,
            cpu_name: self.cpu_name.clone(),
            cpu_mhz: cpu_sample.live_mhz,
            cpu_mhz_is_live: cpu_sample.cpu_mhz_is_live,
            net_adapter_name,
            net_adapters,
            active_net_adapter_luid: self.selected_net_adapter,
            net_link_speed_bps,
            process_count: records.len() as u32,
            logical_cpus: self.logical_cpus,
            per_core_cpu,
            gpu_name: self
                .gpu
                .as_ref()
                .map(|g| g.name.clone())
                .unwrap_or_default(),
            gpu_vram_total_bytes: self.gpu.as_ref().map_or(0, |g| g.dedicated_vram_bytes),
            gpu_vram_used_bytes,
            gpu_shared_vram_used_bytes,
            gpu_utilization_percent,
            gpus,
            gpu_process_engines,
            npus,
            uptime_secs: timestamp_ms / 1000,
            ..Default::default()
        };
        self.current.clear();
        Self::check_stop(&self.stop_flag)?;
        let mut window_info = process::collect_window_info();
        let mut meta_enriched = 0usize;
        let mut processes = Vec::with_capacity(records.len());
        for (mut process, counters) in records {
            Self::check_stop(&self.stop_flag)?;
            let (cpu, kernel_pct, user_pct, process_io) = counters.rates(
                self.previous.get(&process.pid),
                elapsed_secs,
                self.logical_cpus,
            );
            // PID 0 accounts for idle time, not CPU usage.
            if process.pid == 0 {
                process.cpu_percent = 0.0;
                process.kernel_percent = 0.0;
                process.user_percent = 0.0;
            } else {
                process.cpu_percent = cpu;
                process.kernel_percent = kernel_pct;
                process.user_percent = user_pct;
            }
            let continuous = elapsed_secs.is_finite()
                && elapsed_secs >= MIN_RATE_DT_SECS
                && counters.continuous_with(self.previous.get(&process.pid));
            if continuous {
                process.disk_bytes_per_sec = etw_rates
                    .as_ref()
                    .map_or(process_io, |r| r.disk_rate(process.pid, process_io));
                let fallback_net = net_per_pid
                    .as_ref()
                    .and_then(|s| s.rates.get(&process.pid).copied())
                    .unwrap_or(0);
                process.net_bps = etw_rates
                    .as_ref()
                    .map_or(fallback_net, |r| r.net_rate(process.pid, fallback_net));
                if let Some(&value) = gpu_per_pid.get(&process.pid) {
                    process.gpu_percent = value;
                    if value == 0.0 {
                        summary.gpu_idle_pids.insert(process.pid);
                    }
                } else {
                    process.gpu_percent = 0.0;
                }
                if need_dedicated || need_shared {
                    process.gpu_dedicated_bytes = gpu_per_pid_dedicated
                        .get(&process.pid)
                        .copied()
                        .unwrap_or(0);
                    process.gpu_shared_bytes =
                        gpu_per_pid_shared.get(&process.pid).copied().unwrap_or(0);
                }
            } else {
                summary.pid_rates_pending.push(ProcessKey::from(&process));
                process.net_bps = 0;
                process.disk_bytes_per_sec = 0;
                process.gpu_percent = 0.0;
                process.gpu_dedicated_bytes = 0;
                process.gpu_shared_bytes = 0;
            }

            if process.pid > 4 {
                let key = (process.pid, process.create_time);
                if !self.meta_cache.contains_key(&key)
                    && retry_due(self.retry_meta.get(&key), timestamp_ms)
                    && meta_batch_limit.is_none_or(|limit| meta_enriched < limit)
                {
                    let meta = process::query_process_meta(
                        process.pid,
                        Some(process.create_time),
                        &mut self.desc_cache,
                        &mut self.sid_cache,
                        &mut self.user_cache,
                    );
                    meta_enriched += 1;
                    if !meta.exe_path.is_empty() {
                        self.meta_cache.insert(key, meta);
                        self.retry_meta.remove(&key);
                    } else {
                        self.retry_meta
                            .insert(key, timestamp_ms.saturating_add(5_000));
                        process.user = meta.user;
                        process.arch = meta.arch;
                        process.integrity = meta.integrity;
                    }
                }
                if let Some(meta) = self.meta_cache.get(&key) {
                    process.exe_path = meta.exe_path.clone();
                    process.file_description = meta.file_description.clone();
                    process.subprocess_role = meta.subprocess_role;
                    process.semantic_tag = meta.semantic_tag.clone();
                    process.user = meta.user.clone();
                    process.arch = meta.arch.clone();
                    process.integrity = meta.integrity.clone();
                    process.is_efficiency_mode =
                        process::query_efficiency_mode(process.pid, Some(process.create_time));
                }
                if (self.extra_cols_mask & EXTRA_COL_COMMAND_LINE) != 0 {
                    if !self.cmd_cache.contains_key(&key)
                        && retry_due(self.retry_cmd.get(&key), timestamp_ms)
                    {
                        match process::query_process_command_line(process.pid, process.create_time)
                        {
                            Ok(command) => {
                                self.cmd_cache.insert(key, Arc::from(command));
                                self.retry_cmd.remove(&key);
                            }
                            Err(_) => {
                                self.retry_cmd
                                    .insert(key, timestamp_ms.saturating_add(5_000));
                            }
                        }
                    }
                    process.command_line =
                        Arc::clone(self.cmd_cache.get(&key).unwrap_or(&self.empty_str));
                } else {
                    process.command_line = Arc::clone(&self.empty_str);
                }
                if (self.extra_cols_mask & EXTRA_COL_FILE_VERSION) != 0
                    && !process.exe_path.is_empty()
                {
                    let ver = if let Some(cached) = self.ver_cache.get(&process.exe_path) {
                        Arc::clone(cached)
                    } else {
                        let v: Arc<str> =
                            Arc::from(process::query_file_version(&process.exe_path).as_str());
                        if self.ver_cache.len() < 1024 {
                            self.ver_cache
                                .insert(Arc::clone(&process.exe_path), Arc::clone(&v));
                        }
                        v
                    };
                    process.file_version = ver;
                } else {
                    process.file_version = Arc::clone(&self.empty_str);
                }
                if continuous {
                    process.has_visible_window = window_info.visible_pids.contains(&process.pid);
                    if let Some((title, hung)) = window_info.titles.remove(&process.pid) {
                        process.window_title = title;
                        process.is_hung = hung;
                    }
                }
            } else {
                process.semantic_tag = semantic::classify_semantic_tag(&process.name, None, None);
                process.user = "SYSTEM".into();
                process.integrity = crate::i18n::strings().core.integrity_system.to_owned();
            }
            process.category = classify_process_category(
                process.pid,
                &process.name,
                &process.exe_path,
                process.has_visible_window,
            );

            summary.thread_count = summary.thread_count.saturating_add(process.threads);
            summary.handle_count = summary.handle_count.saturating_add(process.handles);
            if process.pid == std::process::id() {
                summary.self_private_bytes = process.private_working_set;
            }
            self.current.insert(process.pid, counters);
            process.name.shrink_to_fit();
            process.window_title.shrink_to_fit();
            processes.push(process);
        }
        let meta_cache = &self.meta_cache;
        webview::resolve_webview_hosts_with_cmdlines(&mut processes, |pid, created| {
            meta_cache
                .get(&(pid, created))
                .map(|m| m.webview_cmdline.as_ref())
        });
        let (compressed_bytes, compression_status) = collect_memory_compression(&processes);
        summary.memory_compressed_bytes = compressed_bytes;
        summary.memory_compression_status = compression_status;
        summary.gpu_process_engines.retain(|engine| {
            self.current
                .get(&engine.pid)
                .is_some_and(|curr| curr.continuous_with(self.previous.get(&engine.pid)))
        });
        let live = |&(pid, created): &(u32, i64), _: &mut u64| {
            self.current
                .get(&pid)
                .is_some_and(|p| p.create_time == created)
        };
        self.retry_meta.retain(live);
        self.retry_cmd.retain(live);
        self.meta_cache.retain(|&(pid, created), _| {
            self.current
                .get(&pid)
                .is_some_and(|p| p.create_time == created)
        });
        if !self.cmd_cache.is_empty() {
            self.cmd_cache.retain(|&(pid, created), _| {
                self.current
                    .get(&pid)
                    .is_some_and(|p| p.create_time == created)
            });
        }
        let live_paths: HashSet<&str> = processes
            .iter()
            .filter(|p| !p.exe_path.is_empty())
            .map(|p| p.exe_path.as_ref())
            .collect();
        let live_users: HashSet<&str> = processes
            .iter()
            .filter(|p| !p.user.is_empty())
            .map(|p| p.user.as_ref())
            .collect();
        self.desc_cache
            .retain(|path, _| live_paths.contains(path.as_ref()));
        if !self.ver_cache.is_empty() {
            self.ver_cache
                .retain(|path, _| live_paths.contains(path.as_ref()));
        }
        self.sid_cache
            .retain(|_, user| live_users.contains(user.as_ref()));
        self.user_cache
            .retain(|user| live_users.contains(user.as_ref()));
        self.checkpoint()?;
        let (ports, status) = collect_optional(include_ports, || {
            collect_ports(&mut self.port_buffer, &processes)
        });
        summary.port_status = status;
        std::mem::swap(&mut self.previous, &mut self.current);
        self.last_sample = Some(sampled_at);
        self.previous_net_adapters = next_net_adapters;
        Ok(SystemSnapshot {
            timestamp_ms,
            summary,
            processes,
            ports,
        })
    }
}

fn process_io_source(etw: Option<&etw::EtwRates>) -> ProcessIoSource {
    if etw.is_some_and(|rates| rates.disk_valid) {
        ProcessIoSource::PhysicalDisk
    } else {
        ProcessIoSource::ProcessTransfers
    }
}

fn collect_memory_compression(
    processes: &[ProcessSample],
) -> (Option<u64>, MemoryCompressionStatus) {
    const STATUS_PRIVILEGE_NOT_HELD: i32 = 0xc0000061_u32 as i32;
    let store_res = nt::query_memory_compression_store_bytes();
    let store_bytes = store_res.as_ref().ok().copied();
    let process_bytes = memory::compressed_from_processes(processes);
    if let Some(bytes) = memory::choose_compressed_bytes(store_bytes, process_bytes) {
        return (Some(bytes), MemoryCompressionStatus::Measured(bytes));
    }
    let status = match store_res {
        Err(CoreError::AccessDenied) => MemoryCompressionStatus::PermissionDenied,
        Err(CoreError::NtStatus(code)) if code == STATUS_PRIVILEGE_NOT_HELD => {
            MemoryCompressionStatus::PermissionDenied
        }
        _ => MemoryCompressionStatus::Unavailable,
    };
    (None, status)
}

pub(crate) fn step_process_net_fallback<'a>(
    etw_net_valid: bool,
    tracker: &'a mut net::ProcessNetTracker,
    last_sample: &mut Option<Instant>,
    now: Instant,
    sample_fn: impl FnOnce(&'a mut net::ProcessNetTracker, f64) -> net::ProcessNetSample<'a>,
) -> Option<net::ProcessNetSample<'a>> {
    if etw_net_valid {
        tracker.reset();
        *last_sample = None;
        return None;
    }
    let elapsed = last_sample.map_or(0.0, |last| now.duration_since(last).as_secs_f64());
    *last_sample = Some(now);
    Some(sample_fn(tracker, elapsed))
}

struct AdapterFrame {
    net_adapters: Vec<NetworkAdapterSample>,
    next_net_adapters: HashMap<u64, net::NetworkCounters>,
    net_pending_luids: Vec<u64>,
}

fn sample_network(
    raw_adapters: Vec<net::CollectedAdapter>,
    previous: &HashMap<u64, net::NetworkCounters>,
    elapsed_secs: f64,
) -> AdapterFrame {
    let mut net_pending_luids = Vec::new();
    let mut next_net_adapters = HashMap::with_capacity(raw_adapters.len());
    let mut net_adapters = Vec::with_capacity(raw_adapters.len());
    for adapter in raw_adapters {
        let (rx_bytes_per_sec, tx_bytes_per_sec) = adapter
            .counters
            .comparable_rates(previous.get(&adapter.luid), elapsed_secs)
            .unwrap_or_else(|| {
                net_pending_luids.push(adapter.luid);
                (0, 0)
            });
        next_net_adapters.insert(adapter.luid, adapter.counters);
        net_adapters.push(NetworkAdapterSample {
            luid: adapter.luid,
            name: adapter.name,
            description: adapter.description,
            is_hardware: adapter.is_hardware,
            is_default_egress: adapter.is_default_egress,
            rx_bytes_per_sec,
            tx_bytes_per_sec,
            link_speed_bps: adapter.link_speed_bps,
        });
    }
    // Replacing (rather than extending) the baseline drops disappeared interfaces.
    AdapterFrame {
        net_adapters,
        next_net_adapters,
        net_pending_luids,
    }
}

fn select_network_summary(
    adapters: &[NetworkAdapterSample],
    selected_luid: Option<u64>,
) -> (u64, u64, String, u64) {
    if let Some(luid) = selected_luid {
        return match adapters.iter().find(|a| a.luid == luid) {
            Some(a) => (
                a.rx_bytes_per_sec,
                a.tx_bytes_per_sec,
                a.name.clone(),
                a.link_speed_bps,
            ),
            None => (
                0,
                0,
                crate::i18n::strings()
                    .core
                    .net_adapter_disconnected
                    .to_owned(),
                0,
            ),
        };
    }
    let hw: Vec<&NetworkAdapterSample> = adapters.iter().filter(|a| a.is_hardware).collect();
    let active: Vec<&NetworkAdapterSample> = if hw.is_empty() {
        adapters.iter().collect()
    } else {
        hw
    };
    let mut rx = 0_u64;
    let mut tx = 0_u64;
    let mut total_link = 0_u64;
    for a in &active {
        rx = rx.saturating_add(a.rx_bytes_per_sec);
        tx = tx.saturating_add(a.tx_bytes_per_sec);
        total_link = total_link.saturating_add(a.link_speed_bps);
    }
    let label = match active.as_slice() {
        [] => String::new(),
        [only] => only.name.clone(),
        many => {
            let s = &crate::i18n::strings().core;
            format!(
                "{}{}{}",
                s.net_all_adapters_prefix,
                many.len(),
                s.net_all_adapters_suffix
            )
        }
    };
    (rx, tx, label, total_link)
}

pub fn list_listening_ports(processes: &[ProcessSample]) -> Result<Vec<ListeningPort>, CoreError> {
    ports::collect(&mut Vec::new(), processes)
}

#[inline(never)]
pub fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[inline(never)]
pub fn decode_utf16_nul(units: &[u16]) -> String {
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

#[inline(never)]
pub fn to_lowercase_unicode(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    let mut utf16: Vec<u16> = s.encode_utf16().collect();
    if !utf16.is_empty() {
        // SAFETY: `utf16` is a valid mutable UTF-16 buffer; `CharLowerBuffW` mutates it in place.
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::CharLowerBuffW(&mut utf16);
        }
    }
    String::from_utf16_lossy(&utf16)
}

/// Builds a binary Windows NLS collation sort key matching Windows Task Manager ordering:
/// English/Latin sorted case-insensitively `a-z`, digits sorted numerically, and Simplified
/// Chinese sorted by Pinyin `a-z` via `LCMapStringEx("zh-CN", LCMAP_SORTKEY | ...)`.
#[inline(never)]
pub fn locale_sort_key(s: &str) -> Vec<u8> {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::Globalization::{LCMAP_SORTKEY, LCMapStringEx, NORM_IGNORECASE};
    use windows::core::w;

    const SORT_DIGITSASNUMBERS: u32 = 0x0000_0008;

    if s.is_empty() {
        return Vec::new();
    }
    let utf16: Vec<u16> = s.encode_utf16().collect();
    if utf16.is_empty() {
        return Vec::new();
    }
    let flags = LCMAP_SORTKEY | NORM_IGNORECASE.0 | SORT_DIGITSASNUMBERS;
    // SAFETY: With `LCMAP_SORTKEY`, `LCMapStringEx` queries the required sort-key byte count
    // when `lpdeststr` is `None`.
    let needed_bytes =
        unsafe { LCMapStringEx(w!("zh-CN"), flags, &utf16, None, None, None, LPARAM(0)) };
    if needed_bytes <= 0 {
        return to_lowercase_unicode(s).into_bytes();
    }
    let byte_len = needed_bytes as usize;
    // SAFETY: With `LCMAP_SORTKEY`, `LCMapStringEx` interprets `cchDest` in bytes while the
    // `windows` binding passes `slice.len()`. Allocate `byte_len` `u16` elements so both
    // `cchDest == byte_len` and the underlying buffer (`byte_len * 2` bytes) are sufficient.
    let mut wide_buf = vec![0u16; byte_len];
    // SAFETY: `utf16` is a valid NUL-terminated UTF-16 buffer and `wide_buf` has
    // at least `byte_len` UTF-16 elements as required for `LCMAP_SORTKEY` output.
    let written = unsafe {
        LCMapStringEx(
            w!("zh-CN"),
            flags,
            &utf16,
            Some(&mut wide_buf),
            None,
            None,
            LPARAM(0),
        )
    };
    if written <= 0 || (written as usize) > byte_len {
        return to_lowercase_unicode(s).into_bytes();
    }
    // SAFETY: `wide_buf` has `byte_len * 2` initialized bytes and `LCMapStringEx` wrote
    // `written` sort-key bytes at its start.
    let bytes =
        unsafe { std::slice::from_raw_parts(wide_buf.as_ptr().cast::<u8>(), written as usize) };
    bytes.to_vec()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod telemetry_tests;
