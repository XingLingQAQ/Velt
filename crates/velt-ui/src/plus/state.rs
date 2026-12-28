//! Velt+ shared UI state (compiled only with the `plus` feature).

use velt_core::plus::{
    AlertRule, BigPoolEntry, EtwDiagSnapshot, GpuSensorSummary, HardwareSensorSnapshot,
    KernelDriverInfo, PawnIoStatus, PoolTagDelta, PoolTagInfo, PostAlertAction, TriggeredAlert,
    WebhookPreset, etw_diag_flags,
};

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
    pub etw_running: bool,
    pub etw_busy: bool,
    pub etw_flags: u32,
    pub etw_view: PlusEtwView,
    pub etw_snapshot: Option<EtwDiagSnapshot>,
    pub etw_error: Option<String>,

    // Phase 1: Kernel & Driver Audit
    pub audit_view: PlusAuditView,
    pub driver_filter: PlusDriverFilter,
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
            audit_view: PlusAuditView::Drivers,
            driver_filter: PlusDriverFilter::All,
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
