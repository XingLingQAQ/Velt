//! Velt+ shared UI state (compiled only with the `plus` feature).

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use velt_core::plus::{
    AlertRule, BigPoolEntry, DriverLatencyEntry, EtwDiagSnapshot, GpuSensorSummary,
    HardwareSensorSnapshot, KernelDriverInfo, PawnIoStatus, PoolTagDelta, PoolTagInfo,
    PostAlertAction, ProcessEtwActivity, TriggeredAlert, WebhookPreset, compute_pool_tag_deltas,
    etw_diag_flags,
};

/// Top-level tab inside the redesigned Kernel page (`延迟` / `驱动` / `内核内存`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlusKernelTab {
    #[default]
    Latency,
    Drivers,
    Pools,
}

/// One completed ETW snapshot window, usually about a second.
#[derive(Debug, Clone)]
pub struct KernelTimelineSample {
    pub id: u64,
    pub unix_secs: u64,
    pub end: Instant,
    pub window_ms: u64,
    pub flags: u32,
    pub top_dpc_us: u64,
    pub top_dpc_driver: String,
    pub top_isr_us: u64,
    pub top_isr_driver: String,
    pub cswitch_k_per_sec: f32,
    pub drivers: Vec<DriverLatencyEntry>,
    pub processes: Vec<ProcessEtwActivity>,
}

pub const KERNEL_TIMELINE_SPAN: Duration = Duration::from_secs(60);
const MAX_KERNEL_SAMPLES: usize = 600;
const MAX_KERNEL_EVENTS: usize = 200;
const MAX_POOL_SAMPLES: usize = 60;
const POOL_GROWTH_SAMPLES: usize = 10;
const MIB: u64 = 1024 * 1024;
pub const KERNEL_DPC_LIMIT_US: u64 = 500;

#[derive(Debug, Clone, Copy)]
pub(crate) enum KernelEventTime {
    WindowEnd(u64),
    SinceTraceStart(i64),
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum KernelEventKind {
    Dpc(u64),
    Isr(u64),
    Process { pid: u32, start: bool },
    HardFaults(u64),
}

#[derive(Debug, Clone)]
pub(crate) struct KernelEvent {
    pub time: KernelEventTime,
    pub subject: String,
    pub kind: KernelEventKind,
}

#[derive(Debug, Clone)]
struct KernelTimelinePin {
    id: u64,
    samples: VecDeque<KernelTimelineSample>,
}

#[derive(Debug, Clone, Default)]
struct KernelEventLog {
    rows: VecDeque<KernelEvent>,
    frozen: Option<(u64, VecDeque<KernelEvent>)>,
    count: u64,
    // Bound deduplication to the most recent batches; the collector drains each window.
    lifecycle_keys: VecDeque<(i64, u32, bool)>,
    lifecycle_seen: HashSet<(i64, u32, bool)>,
}

impl KernelEventLog {
    fn append(&mut self, event: KernelEvent) {
        if self.rows.len() == MAX_KERNEL_EVENTS {
            self.rows.pop_back();
        }
        self.rows.push_front(event);
        self.count += 1;
    }

    fn remember_lifecycle(&mut self, key: (i64, u32, bool)) -> bool {
        if !self.lifecycle_seen.insert(key) {
            return false;
        }
        if self.lifecycle_keys.len() == MAX_KERNEL_EVENTS * 2
            && let Some(old) = self.lifecycle_keys.pop_front()
        {
            self.lifecycle_seen.remove(&old);
        }
        self.lifecycle_keys.push_back(key);
        true
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PoolHistory {
    first_bytes: u64,
    pub recent: VecDeque<u64>,
}

impl PoolHistory {
    fn push(&mut self, bytes: u64) {
        if self.recent.is_empty() {
            self.first_bytes = bytes;
        }
        if self.recent.len() == MAX_POOL_SAMPLES {
            self.recent.pop_front();
        }
        self.recent.push_back(bytes);
    }

    pub fn change_mib(&self) -> Option<f64> {
        (self.recent.len() >= 2)
            .then(|| (*self.recent.back().unwrap() as f64 - self.first_bytes as f64) / MIB as f64)
    }

    pub fn growing(&self) -> Option<bool> {
        let first = *self.recent.front()?;
        let last = *self.recent.back()?;
        (self.recent.len() >= POOL_GROWTH_SAMPLES).then(|| {
            let rises = self
                .recent
                .iter()
                .zip(self.recent.iter().skip(1))
                .filter(|(a, b)| b > a)
                .count();
            last.saturating_sub(first) >= MIB && rises * 10 >= (self.recent.len() - 1) * 7
        })
    }
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KernelDriverSort {
    Priority,
    Name,
    NameDescending,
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
    pub memory_advanced_open: bool,

    // Phase 2: On-demand Kernel ETW
    pub kernel_tab: PlusKernelTab,
    pub etw_running: bool,
    pub etw_busy: bool,
    pub etw_flags: u32,
    pub etw_view: PlusEtwView,
    pub etw_snapshot: Option<EtwDiagSnapshot>,
    pub etw_error: Option<String>,
    pub kernel_samples: VecDeque<KernelTimelineSample>,
    kernel_next_sample_id: u64,
    kernel_pin: Option<KernelTimelinePin>,
    kernel_events: KernelEventLog,
    pub(crate) kernel_events_rect: Option<crate::painter::Rect>,
    pub kernel_events_expanded: bool,
    pub(crate) kernel_has_inspected: bool,
    pub kernel_focus_driver: Option<String>,
    pub kernel_latency_by_process: bool,

    // Phase 1: Kernel & Driver Audit
    pub audit_view: PlusAuditView,
    pub driver_filter: PlusDriverFilter,
    pub driver_search: String,
    pub kernel_selected_driver: Option<String>,
    pub kernel_driver_detail_open: bool,
    pub kernel_driver_reveal_selection: bool,
    pub kernel_driver_list_offset: f32,
    pub(crate) kernel_driver_detail_scroll: crate::components::scroll::ScrollState,
    pub(crate) kernel_driver_sort: KernelDriverSort,
    pub pool_growing_only: bool,
    pub kernel_open_pool: Option<String>,
    pub(crate) pool_history: HashMap<String, PoolHistory>,
    pub audit_loading: bool,
    pub drivers: Vec<KernelDriverInfo>,
    pub driver_file_digests: HashMap<String, Result<String, String>>,
    pub(crate) rendered_driver_file: String,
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
            memory_advanced_open: false,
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
            kernel_samples: VecDeque::with_capacity(64),
            kernel_next_sample_id: 1,
            kernel_pin: None,
            kernel_events: KernelEventLog::default(),
            kernel_events_rect: None,
            kernel_events_expanded: false,
            kernel_has_inspected: false,
            kernel_focus_driver: None,
            kernel_latency_by_process: false,
            audit_view: PlusAuditView::Drivers,
            driver_filter: PlusDriverFilter::All,
            driver_search: String::new(),
            kernel_selected_driver: None,
            kernel_driver_detail_open: false,
            kernel_driver_reveal_selection: true,
            kernel_driver_list_offset: 0.0,
            kernel_driver_detail_scroll: Default::default(),
            kernel_driver_sort: KernelDriverSort::Priority,
            pool_growing_only: false,
            kernel_open_pool: None,
            pool_history: HashMap::new(),
            audit_loading: false,
            drivers: Vec::new(),
            driver_file_digests: HashMap::new(),
            rendered_driver_file: String::new(),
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
    /// The file in the visible driver inspector, not every module in the list.
    pub fn visible_driver_file(&self) -> Option<&str> {
        (!self.rendered_driver_file.is_empty()).then_some(self.rendered_driver_file.as_str())
    }

    /// Record a completed ETW collection window. An inactive response is not a zero sample.
    pub fn push_etw_snapshot(&mut self, snap: EtwDiagSnapshot) {
        let unix_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        self.push_etw_snapshot_at(snap, Instant::now(), unix_secs);
    }

    pub(crate) fn push_etw_snapshot_at(
        &mut self,
        snap: EtwDiagSnapshot,
        end: Instant,
        unix_secs: u64,
    ) {
        if !snap.active || snap.window_ms == 0 {
            self.etw_snapshot = Some(snap);
            return;
        }
        let top_dpc = snap
            .dpc_isr_top
            .iter()
            .filter(|d| d.dpc_count > 0)
            .max_by_key(|d| d.dpc_max_us);
        let top_isr = snap
            .dpc_isr_top
            .iter()
            .filter(|d| d.isr_count > 0)
            .max_by_key(|d| d.isr_max_us);
        let win_secs = (snap.window_ms as f32) / 1000.0;
        let total_cswitch: u64 = snap
            .process_activity_top
            .iter()
            .map(|p| p.context_switches)
            .sum();
        let cswitch_k_per_sec = (total_cswitch as f32 / win_secs) / 1000.0;

        let id = self.kernel_next_sample_id;
        self.kernel_next_sample_id = self.kernel_next_sample_id.saturating_add(1);
        while self.kernel_samples.len() >= MAX_KERNEL_SAMPLES
            || self
                .kernel_samples
                .front()
                .is_some_and(|s| end.saturating_duration_since(s.end) >= KERNEL_TIMELINE_SPAN)
        {
            self.kernel_samples.pop_front();
        }
        self.kernel_samples.push_back(KernelTimelineSample {
            id,
            unix_secs,
            end,
            window_ms: snap.window_ms,
            flags: snap.active_flags,
            top_dpc_us: top_dpc.map_or(0, |d| d.dpc_max_us),
            top_dpc_driver: top_dpc.map_or_else(String::new, |d| d.driver_name.clone()),
            top_isr_us: top_isr.map_or(0, |d| d.isr_max_us),
            top_isr_driver: top_isr.map_or_else(String::new, |d| d.driver_name.clone()),
            cswitch_k_per_sec,
            drivers: snap.dpc_isr_top.clone(),
            processes: snap.process_activity_top.clone(),
        });
        self.append_kernel_events(&snap, unix_secs);
        self.etw_snapshot = Some(snap);
    }

    fn append_kernel_events(&mut self, snap: &EtwDiagSnapshot, unix_secs: u64) {
        let log = &mut self.kernel_events;
        let mut spikes: HashMap<(&str, bool), u64> = HashMap::new();
        for d in &snap.dpc_isr_top {
            for (is_dpc, flag, us) in [
                (true, etw_diag_flags::DPC, d.dpc_max_us),
                (false, etw_diag_flags::INTERRUPT, d.isr_max_us),
            ] {
                if snap.active_flags & flag != 0 && us > KERNEL_DPC_LIMIT_US {
                    let peak = spikes.entry((&d.driver_name, is_dpc)).or_default();
                    *peak = (*peak).max(us);
                }
            }
        }
        let mut lifecycle: Vec<_> = snap.recent_process_events.iter().collect();
        lifecycle.sort_by_key(|e| e.timestamp_100ns);
        for e in lifecycle {
            if snap.active_flags & etw_diag_flags::PROCESS != 0
                && log.remember_lifecycle((e.timestamp_100ns, e.pid, e.is_start))
            {
                log.append(KernelEvent {
                    time: KernelEventTime::SinceTraceStart(e.timestamp_100ns),
                    subject: if e.image_name.is_empty() {
                        format!("PID {}", e.pid)
                    } else {
                        e.image_name.clone()
                    },
                    kind: KernelEventKind::Process {
                        pid: e.pid,
                        start: e.is_start,
                    },
                });
            }
        }
        for p in &snap.process_activity_top {
            if snap.active_flags & etw_diag_flags::HARD_FAULTS != 0 && p.hard_faults >= 50 {
                log.append(KernelEvent {
                    time: KernelEventTime::WindowEnd(unix_secs),
                    subject: format!("PID {}", p.pid),
                    kind: KernelEventKind::HardFaults(p.hard_faults),
                });
            }
        }
        let mut spikes: Vec<_> = spikes.into_iter().collect();
        spikes.sort_unstable_by(|a, b| (a.1, a.0).cmp(&(b.1, b.0)));
        for ((name, is_dpc), peak) in spikes {
            log.append(KernelEvent {
                time: KernelEventTime::WindowEnd(unix_secs),
                subject: name.to_owned(),
                kind: if is_dpc {
                    KernelEventKind::Dpc(peak)
                } else {
                    KernelEventKind::Isr(peak)
                },
            });
        }
    }

    pub(crate) fn set_kernel_events_hovered(&mut self, hovered: bool) -> bool {
        let log = &mut self.kernel_events;
        match (hovered, log.frozen.is_some()) {
            (true, false) if !log.rows.is_empty() => {
                log.frozen = Some((log.count, log.rows.clone()))
            }
            (false, true) => log.frozen = None,
            _ => return false,
        }
        true
    }

    pub fn clear_kernel_event_hover(&mut self) {
        self.kernel_events_rect = None;
        self.set_kernel_events_hovered(false);
    }

    pub fn toggle_kernel_driver_sort(&mut self) {
        self.kernel_driver_sort = match self.kernel_driver_sort {
            KernelDriverSort::Priority => KernelDriverSort::Name,
            KernelDriverSort::Name => KernelDriverSort::NameDescending,
            KernelDriverSort::NameDescending => KernelDriverSort::Priority,
        };
        self.kernel_driver_reveal_selection = true;
    }

    pub fn reset_kernel_driver_detail_scroll(&mut self) {
        self.kernel_driver_detail_scroll = Default::default();
    }

    pub fn dismiss_kernel_latency_selection(&mut self) -> bool {
        if self.kernel_pin.is_some() {
            self.pin_kernel_sample(None);
            true
        } else {
            self.kernel_focus_driver.take().is_some()
        }
    }

    pub(crate) fn kernel_events(&self) -> (&VecDeque<KernelEvent>, Option<u64>) {
        let log = &self.kernel_events;
        match &log.frozen {
            Some((count, rows)) => (rows, Some(log.count - count)),
            None => (&log.rows, None),
        }
    }

    pub(crate) fn displayed_kernel_samples(&self) -> &VecDeque<KernelTimelineSample> {
        self.kernel_pin
            .as_ref()
            .map_or(&self.kernel_samples, |p| &p.samples)
    }

    pub(crate) fn pinned_kernel_sample(&self) -> Option<&KernelTimelineSample> {
        let pin = self.kernel_pin.as_ref()?;
        pin.samples.iter().find(|s| s.id == pin.id)
    }

    pub fn pin_kernel_sample(&mut self, id: Option<u64>) {
        let Some(id) = id else {
            self.kernel_pin = None;
            return;
        };
        if let Some(pin) = &mut self.kernel_pin {
            if pin.id == id {
                self.kernel_pin = None;
            } else if pin.samples.iter().any(|s| s.id == id) {
                pin.id = id;
            }
        } else if self.kernel_samples.iter().any(|s| s.id == id) {
            self.kernel_pin = Some(KernelTimelinePin {
                id,
                samples: self.kernel_samples.clone(),
            });
            self.kernel_has_inspected = true;
        }
    }

    /// Clear rolling Kernel latency statistics, pin, and focus.
    pub fn reset_kernel_stats(&mut self) {
        self.kernel_samples.clear();
        self.kernel_pin = None;
        self.kernel_events = KernelEventLog::default();
        self.kernel_events_rect = None;
        self.kernel_focus_driver = None;
        self.etw_snapshot = None;
    }

    /// Record a new PoolTag snapshot, computing deltas and appending sparkline history.
    pub fn record_pool_tags(&mut self, mut list: Vec<PoolTagInfo>) {
        list.sort_unstable_by(|a, b| {
            b.total_used_bytes()
                .cmp(&a.total_used_bytes())
                .then_with(|| a.tag.cmp(&b.tag))
        });
        if !self.pool_tags.is_empty() {
            self.pool_deltas = compute_pool_tag_deltas(&self.pool_tags, &list);
        }
        let observed: HashSet<_> = list.iter().take(48).map(|item| item.tag.as_str()).collect();
        self.pool_history
            .retain(|tag, _| observed.contains(tag.as_str()));
        for item in list.iter().take(48) {
            self.pool_history
                .entry(item.tag.clone())
                .or_default()
                .push(item.total_used_bytes());
        }
        self.pool_tags = list;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_core::plus::ProcessLifecycleEvent;

    fn snapshot(window_ms: u64) -> EtwDiagSnapshot {
        EtwDiagSnapshot {
            active: true,
            active_flags: etw_diag_flags::PROCESS,
            window_ms,
            ..EtwDiagSnapshot::inactive()
        }
    }

    #[test]
    fn kernel_events_deduplicate_pause_and_resume_without_losing_new_rows() {
        let mut state = PlusUiState::default();
        let start = Instant::now();
        let original = ProcessLifecycleEvent {
            timestamp_100ns: 20_000_000,
            pid: 57,
            parent_pid: 11,
            is_start: true,
            image_name: "editor.exe".into(),
        };
        let mut snap = snapshot(800);
        snap.recent_process_events.push(original.clone());
        state.push_etw_snapshot_at(snap.clone(), start, 20);
        assert!(state.set_kernel_events_hovered(true));
        state.push_etw_snapshot_at(snap.clone(), start + Duration::from_secs(1), 21);
        assert_eq!(state.kernel_events().1, Some(0));
        snap.recent_process_events.push(ProcessLifecycleEvent {
            timestamp_100ns: 40_000_000,
            is_start: false,
            ..original
        });
        state.push_etw_snapshot_at(snap, start + Duration::from_secs(2), 22);
        assert_eq!(state.kernel_events().0.len(), 1);
        assert_eq!(state.kernel_events().1, Some(1));
        assert!(state.set_kernel_events_hovered(false));
        assert_eq!(state.kernel_events().0.len(), 2);
        assert!(matches!(
            state.kernel_events().0[0].kind,
            KernelEventKind::Process {
                start: false,
                pid: 57
            }
        ));
    }

    #[test]
    fn kernel_selection_keeps_chart_and_data_after_live_window_expires() {
        let mut state = PlusUiState::default();
        let start = Instant::now();
        state.push_etw_snapshot_at(snapshot(800), start, 11);
        state.push_etw_snapshot_at(snapshot(1250), start + Duration::from_secs(2), 13);
        let id = state.kernel_samples[0].id;
        state.pin_kernel_sample(Some(id));
        state.push_etw_snapshot_at(EtwDiagSnapshot::inactive(), start, 14);
        state.push_etw_snapshot_at(snapshot(0), start, 14);
        assert_eq!(state.kernel_samples.len(), 2);
        state.push_etw_snapshot_at(snapshot(690), start + Duration::from_secs(62), 73);
        assert_eq!(state.displayed_kernel_samples().len(), 2);
        assert_eq!(state.pinned_kernel_sample().unwrap().window_ms, 800);
        state.pin_kernel_sample(Some(id));
        assert!(state.pinned_kernel_sample().is_none());
        assert_eq!(state.displayed_kernel_samples().len(), 1);
        assert_eq!(state.displayed_kernel_samples()[0].window_ms, 690);
    }

    #[test]
    fn pool_growth_requires_repeated_increases_and_preserves_first_sample() {
        let mut history = PoolHistory::default();
        for _ in 0..POOL_GROWTH_SAMPLES - 1 {
            history.push(MIB);
        }
        assert_eq!(history.growing(), None);
        history.push(5 * MIB);
        assert_eq!(history.growing(), Some(false));
        assert_eq!(history.change_mib(), Some(4.0));
        let steady = PoolHistory {
            first_bytes: MIB,
            recent: [MIB; POOL_GROWTH_SAMPLES].into(),
        };
        assert_eq!(steady.growing(), Some(false));
        for i in 1..=MAX_POOL_SAMPLES {
            history.push((5 + i as u64) * MIB);
        }
        assert_eq!(history.recent.len(), MAX_POOL_SAMPLES);
        assert_eq!(history.growing(), Some(true));
        assert_eq!(history.change_mib(), Some((4 + MAX_POOL_SAMPLES) as f64));
    }
}
