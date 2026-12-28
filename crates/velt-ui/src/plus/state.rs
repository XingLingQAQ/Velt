//! Velt+ shared UI state (compiled only with the `plus` feature).

use std::collections::{HashMap, VecDeque};

use velt_core::plus::{
    AlertRule, BigPoolEntry, DriverLatencyEntry, EtwDiagSnapshot, GpuSensorSummary,
    HardwareSensorSnapshot, KernelDriverInfo, PawnIoStatus, PoolTagDelta, PoolTagInfo,
    PostAlertAction, TriggeredAlert, WebhookPreset, compute_pool_tag_deltas, etw_diag_flags,
};

/// Top-level tab inside the redesigned Kernel page (`延迟` / `驱动` / `内核内存`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlusKernelTab {
    #[default]
    Latency,
    Drivers,
    Pools,
}

/// One real 1-second rolling timeline sample captured from live ETW snapshots.
#[derive(Debug, Clone)]
pub struct KernelTimelineSample {
    pub id: u64,
    pub unix_secs: u64,
    pub top_dpc_us: u64,
    pub top_dpc_driver: String,
    pub top_isr_us: u64,
    pub top_isr_driver: String,
    pub cswitch_k_per_sec: f32,
    pub drivers: Vec<DriverLatencyEntry>,
}

/// Maximum rolling samples kept for the 60-second Kernel latency timeline & pool sparklines.
pub const KERNEL_TIMELINE_SPAN: usize = 60;
/// DPC latency warning threshold in microseconds (500 µs).
pub const KERNEL_DPC_LIMIT_US: u64 = 500;

/// Top-level workspace inside the Velt+ Diagnostics tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlusSection {
    #[default]
    EtwDiag,
    KernelAudit,
    Sensors,
    AwayAlerts,
}

/// Sub-table selector for ETW Live Diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlusEtwView {
    #[default]
    Drivers,
    Processes,
    Lifecycle,
}

/// Sub-table selector for Kernel & Driver Audit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlusAuditView {
    #[default]
    Drivers,
    PoolTags,
    BigPools,
}

/// Signature filter for Loaded Kernel Drivers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlusDriverFilter {
    #[default]
    All,
    Unsigned,
    ThirdParty,
    Microsoft,
}

/// Draft rule kind selector for quick-adding Away Mode rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlusRuleDraftKind {
    #[default]
    ProcessExit,
    LowLoad,
    HighTemp,
    HighMemory,
}

/// Live connectivity status of the optional `VeltService` LocalSystem bridge.
#[derive(Debug, Clone, Default)]
pub struct PlusServiceStatus {
    pub readonly_pipe_ok: bool,
    pub privileged_pipe_ok: bool,
    pub protocol_version: Option<u32>,
    pub last_error: Option<String>,
}

/// Pending second-confirmation target for closing a remote handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ForceClosePending {
    pub pid: u32,
    pub create_time: i64,
    pub handle_value: u64,
    pub object_address: u64,
    pub object_type_index: u16,
}

/// Complete UI state for the Velt+ shared pages.
#[derive(Debug, Clone)]
pub struct PlusUiState {
    pub section: PlusSection,
    pub pending_force_close: Option<ForceClosePending>,
    /// In-flight state for one-shot deep Windows memory-list commands.
    pub memory_running: [bool; 4],

    // Phase 2: On-demand Kernel ETW
    pub kernel_tab: PlusKernelTab,
    pub etw_running: bool,
    pub etw_busy: bool,
    pub etw_flags: u32,
    pub etw_view: PlusEtwView,
    pub etw_snapshot: Option<EtwDiagSnapshot>,
    pub etw_error: Option<String>,
    pub kernel_samples: VecDeque<KernelTimelineSample>,
    pub kernel_next_sample_id: u64,
    pub kernel_pin_sample: Option<u64>,
    pub kernel_focus_driver: Option<String>,
    pub kernel_latency_by_process: bool,

    // Phase 1: Kernel & Driver Audit
    pub audit_view: PlusAuditView,
    pub driver_filter: PlusDriverFilter,
    pub driver_search: String,
    pub kernel_selected_driver: Option<String>,
    pub pool_growing_only: bool,
    pub pool_history: HashMap<String, VecDeque<f32>>,
    pub audit_loading: bool,
    pub drivers: Vec<KernelDriverInfo>,
    pub pool_tags: Vec<PoolTagInfo>,
    pub pool_deltas: Vec<PoolTagDelta>,
    pub big_pools: Vec<BigPoolEntry>,
    pub audit_error: Option<String>,

    // Phase 3: Hardware Sensors, VeltService & PawnIO
    pub service_status: PlusServiceStatus,
    pub pawnio_status: Option<PawnIoStatus>,
    pub hardware_sensors: Option<HardwareSensorSnapshot>,
    pub gpu_sensor: GpuSensorSummary,
    pub sensors_loading: bool,
    pub sensors_error: Option<String>,
    pub service_busy: bool,
    pub pawnio_busy: bool,
    pub pawnio_progress: Option<String>,

    // Phase 4: Away Mode & Alerts
    pub away_enabled: bool,
    pub away_threshold_secs: u64,
    pub idle_ms: u64,
    pub is_away: bool,
    pub webhook_preset: WebhookPreset,
    pub webhook_url: String,
    pub webhook_url_saved: bool,
    pub webhook_status: Option<String>,
    pub webhook_testing: bool,
    pub rule_draft_kind: PlusRuleDraftKind,
    pub rule_draft_target: String,
    pub rule_draft_action: PostAlertAction,
    pub alert_rules: Vec<AlertRule>,
    pub triggered_alerts: Vec<TriggeredAlert>,
}

impl Default for PlusUiState {
    fn default() -> Self {
        Self {
            section: PlusSection::EtwDiag,
            pending_force_close: None,
            memory_running: [false; 4],
            kernel_tab: PlusKernelTab::Latency,
            etw_running: false,
            etw_busy: false,
            etw_flags: etw_diag_flags::DPC
                | etw_diag_flags::INTERRUPT
                | etw_diag_flags::CSWITCH
                | etw_diag_flags::HARD_FAULTS
                | etw_diag_flags::PROCESS,
            etw_view: PlusEtwView::Drivers,
            etw_snapshot: None,
            etw_error: None,
            kernel_samples: VecDeque::with_capacity(KERNEL_TIMELINE_SPAN),
            kernel_next_sample_id: 1,
            kernel_pin_sample: None,
            kernel_focus_driver: None,
            kernel_latency_by_process: false,
            audit_view: PlusAuditView::Drivers,
            driver_filter: PlusDriverFilter::All,
            driver_search: String::new(),
            kernel_selected_driver: None,
            pool_growing_only: false,
            pool_history: HashMap::new(),
            audit_loading: false,
            drivers: Vec::new(),
            pool_tags: Vec::new(),
            pool_deltas: Vec::new(),
            big_pools: Vec::new(),
            audit_error: None,
            service_status: PlusServiceStatus::default(),
            pawnio_status: None,
            hardware_sensors: None,
            gpu_sensor: GpuSensorSummary::default(),
            sensors_loading: false,
            sensors_error: None,
            service_busy: false,
            pawnio_busy: false,
            pawnio_progress: None,
            away_enabled: false,
            away_threshold_secs: 300,
            idle_ms: 0,
            is_away: false,
            webhook_preset: WebhookPreset::Discord,
            webhook_url: String::new(),
            webhook_url_saved: false,
            webhook_status: None,
            webhook_testing: false,
            rule_draft_kind: PlusRuleDraftKind::ProcessExit,
            rule_draft_target: String::new(),
            rule_draft_action: PostAlertAction::None,
            alert_rules: Vec::new(),
            triggered_alerts: Vec::new(),
        }
    }
}

impl PlusUiState {
    /// Record a live ETW snapshot into the 60-sample rolling Kernel timeline.
    pub fn push_etw_snapshot(&mut self, snap: EtwDiagSnapshot) {
        let unix_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let top_dpc = snap.dpc_isr_top.iter().max_by_key(|d| d.dpc_max_us);
        let top_isr = snap.dpc_isr_top.iter().max_by_key(|d| d.isr_max_us);
        let win_secs = (snap.window_ms.max(100) as f32) / 1000.0;
        let total_cswitch: u64 = snap
            .process_activity_top
            .iter()
            .map(|p| p.context_switches)
            .sum();
        let cswitch_k_per_sec = (total_cswitch as f32 / win_secs) / 1000.0;

        let id = self.kernel_next_sample_id;
        self.kernel_next_sample_id = self.kernel_next_sample_id.saturating_add(1);
        if self.kernel_samples.len() >= KERNEL_TIMELINE_SPAN {
            self.kernel_samples.pop_front();
        }
        self.kernel_samples.push_back(KernelTimelineSample {
            id,
            unix_secs,
            top_dpc_us: top_dpc.map_or(0, |d| d.dpc_max_us),
            top_dpc_driver: top_dpc.map_or_else(String::new, |d| d.driver_name.clone()),
            top_isr_us: top_isr.map_or(0, |d| d.isr_max_us),
            top_isr_driver: top_isr.map_or_else(String::new, |d| d.driver_name.clone()),
            cswitch_k_per_sec,
            drivers: snap.dpc_isr_top.clone(),
        });
        if let Some(pin) = self.kernel_pin_sample
            && self.kernel_samples.front().is_some_and(|first| pin < first.id)
        {
            self.kernel_pin_sample = None;
        }
        self.etw_snapshot = Some(snap);
    }

    /// Clear rolling Kernel latency statistics, pin, and focus.
    pub fn reset_kernel_stats(&mut self) {
        self.kernel_samples.clear();
        self.kernel_pin_sample = None;
        self.kernel_focus_driver = None;
        self.etw_snapshot = None;
    }

    /// Record a new PoolTag snapshot, computing deltas and appending sparkline history.
    pub fn record_pool_tags(&mut self, mut list: Vec<PoolTagInfo>) {
        list.sort_unstable_by_key(|a| std::cmp::Reverse(a.total_used_bytes()));
        if !self.pool_tags.is_empty() {
            self.pool_deltas = compute_pool_tag_deltas(&self.pool_tags, &list);
        }
        for item in list.iter().take(48) {
            let mb = item.total_used_bytes() as f32 / (1024.0 * 1024.0);
            let hist = self
                .pool_history
                .entry(item.tag.clone())
                .or_insert_with(|| VecDeque::with_capacity(KERNEL_TIMELINE_SPAN));
            if hist.len() >= KERNEL_TIMELINE_SPAN {
                hist.pop_front();
            }
            hist.push_back(mb);
        }
        self.pool_tags = list;
    }
}
