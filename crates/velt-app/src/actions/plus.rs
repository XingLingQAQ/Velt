//! Velt+ Diagnostics Hub action dispatch, IPC-first background workers,
//! bounded FIFO webhook/power-action delivery queue, and periodic Away-Mode alert evaluation.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, mpsc};

use velt_core::plus::{
    AlertNotification, AlertRule, AlertRuleKind, AlertSeverity, AlertTelemetrySample, BigPoolEntry,
    DEFAULT_WATCHDOG_TIMEOUT_MS, EtwDiagSnapshot, GpuSensorSummary, HardwareSensorSnapshot,
    KernelDriverInfo, MemoryListCommand, PlusClient, PlusRequest, PlusResponse, PoolTagInfo,
    PostAlertAction, ProcessPrivilegeInfo, ProcessProtectionInfo, WebhookConfig,
    WebhookDeliveryResult, WebhookPreset, close_remote_handle, enumerate_kernel_drivers,
    execute_memory_list_command, execute_post_alert_action, list_process_privileges_for_instance,
    query_big_pools, query_hardware_sensors, query_idle_duration_ms, query_pool_tags,
    query_process_protection_for_instance, send_webhook_notification,
    set_process_privilege_for_instance, snapshot_etw_diag, start_etw_diag, stop_etw_diag,
};
use velt_core::{
    CoreError, DiskSmartHealth, MemoryCleanMode, MemoryCleanReport, MemoryCleanTargets,
    SystemSnapshot, clean_system_memory_with_targets_status, flush_system_file_cache_result,
    now_unix_secs, query_disk_smart_health, query_memory_overview,
};
use velt_ui::{
    ActiveTab, PlusAuditView, PlusKernelTab, PlusRuleDraftKind, PlusSection, PlusServiceStatus,
    UiAction,
};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HWND};
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};

use super::DispatchFlow;
use crate::VeltApp;

/// Tracks which backend owns the currently active ETW diagnostics session so
/// subsequent Snapshot and Stop calls always target that exact session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EtwBackend {
    Service,
    Direct,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum PlusEtwCmd {
    Start { flags: u32 },
    Stop { backend: EtwBackend },
    Snapshot { backend: EtwBackend },
}

#[derive(Debug)]
pub(crate) enum PlusEtwResult {
    Started(Result<EtwBackend, String>),
    Stopped(Result<(), String>),
    Snapshot(Result<EtwDiagSnapshot, String>),
}

#[derive(Debug)]
pub(crate) enum PlusAuditResult {
    Drivers(Result<Vec<KernelDriverInfo>, String>),
    PoolTags(Result<Vec<PoolTagInfo>, String>),
    BigPools(Result<Vec<BigPoolEntry>, String>),
}

pub(crate) type DriverDigestResult = (String, Result<String, String>);

pub(crate) fn read_driver_file_digest(path: String) -> DriverDigestResult {
    // The fingerprint describes the local file on disk, not the loaded image.
    // Raw NT device names and network paths are not driver files we can inspect here.
    use std::path::{Component, Path, Prefix};
    let local_file = matches!(Path::new(&path).components().next(),
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        && Path::new(&path).is_absolute();
    let digest = if local_file {
        velt_core::compute_file_sha256(&path).map_err(|err| match err {
            CoreError::NotFound => plus_tr("File not found", "文件不存在").to_owned(),
            CoreError::AccessDenied => plus_tr("Access denied", "访问被拒绝").to_owned(),
            err => super::fmt_err(plus_tr("Could not read file", "无法读取文件"), &err),
        })
    } else {
        Err(plus_tr("Local file unavailable", "无法访问本地文件").to_owned())
    };
    (path, digest)
}

pub(crate) fn request_visible_driver_digest(app: &mut VeltApp) {
    let Some(ui) = app
        .ui
        .as_mut()
        .filter(|ui| ui.active_tab == ActiveTab::Kernel)
    else {
        return;
    };
    let Some(path) = ui.plus.visible_driver_file() else {
        return;
    };
    if app.plus_driver_digest_pending.as_deref() == Some(path)
        || ui.plus.driver_file_digests.contains_key(path)
    {
        return;
    }
    let path = path.to_owned();
    if let Some(worker) = &app.plus_driver_digest_worker {
        worker.request(path.clone());
        app.plus_driver_digest_pending = Some(path);
    } else {
        ui.plus.driver_file_digests.insert(
            path,
            Err(plus_tr("File check unavailable", "无法检查文件").to_owned()),
        );
        if let Some(hwnd) = app.hwnd {
            velt_win32::invalidate(hwnd);
        }
    }
}

#[derive(Debug)]
pub(crate) struct PlusSensorResult {
    pub service_status: PlusServiceStatus,
    pub hardware: Result<HardwareSensorSnapshot, String>,
}

#[derive(Debug)]
pub(crate) struct PlusServiceUpdateResult {
    pub attempted: bool,
    pub message: Option<String>,
}

/// Authorization token attached to a queued post-alert power action so the
/// delivery worker can verify before executing that the engine was not paused,
/// the originating rule was not disabled/removed, the app is not exiting, and
/// (for away-gated rules) the user is still idle.
#[derive(Debug, Clone)]
pub(crate) struct PowerActionAuth {
    pub action: PostAlertAction,
    pub rule_id: u64,
    pub engine_epoch: u64,
    pub rule_epoch: u64,
    pub only_when_away: bool,
    pub away_threshold_secs: u32,
}

#[derive(Debug, Default)]
struct PowerGateState {
    shutting_down: bool,
    engine_epoch: u64,
    rule_epochs: HashMap<u64, u64>,
}

/// Serializes power-action invalidation against final authorization and OS
/// power-API dispatch under a single mutex so pausing the engine, disabling or
/// deleting a rule, or shutting down cannot race with execution.
#[derive(Debug, Default)]
struct PowerActionGate {
    state: Mutex<PowerGateState>,
}

impl PowerActionGate {
    fn authorize(&self, rule: &AlertRule, action: PostAlertAction) -> Option<PowerActionAuth> {
        if action == PostAlertAction::None {
            return None;
        }
        let guard = self.state.lock().ok()?;
        if guard.shutting_down {
            return None;
        }
        let rule_epoch = guard.rule_epochs.get(&rule.id).copied().unwrap_or(0);
        Some(PowerActionAuth {
            action,
            rule_id: rule.id,
            engine_epoch: guard.engine_epoch,
            rule_epoch,
            only_when_away: rule.only_when_away,
            away_threshold_secs: rule.away_threshold_secs,
        })
    }

    fn invalidate_engine(&self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.engine_epoch = guard.engine_epoch.wrapping_add(1);
        }
    }

    fn invalidate_rule(&self, rule_id: u64) {
        if let Ok(mut guard) = self.state.lock() {
            let entry = guard.rule_epochs.entry(rule_id).or_insert(0);
            *entry = entry.wrapping_add(1);
        }
    }

    fn shutdown(&self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.shutting_down = true;
            guard.engine_epoch = guard.engine_epoch.wrapping_add(1);
        }
    }

    /// Re-verifies authorization and live idle state and, if still valid,
    /// invokes the OS power action while holding the gate lock so no
    /// concurrent invalidation can interleave between check and dispatch.
    fn authorize_and_execute(&self, auth: &PowerActionAuth) -> Option<String> {
        let guard = match self.state.lock() {
            Ok(g) => g,
            Err(_) => {
                return Some("Power action cancelled: authorization state unavailable.".to_owned());
            }
        };
        if guard.shutting_down {
            return Some("Power action cancelled: application is exiting.".to_owned());
        }
        if guard.engine_epoch != auth.engine_epoch {
            return Some("Power action cancelled: away alert engine was paused.".to_owned());
        }
        let current_rule_epoch = guard.rule_epochs.get(&auth.rule_id).copied().unwrap_or(0);
        if current_rule_epoch != auth.rule_epoch {
            return Some("Power action cancelled: alert rule was disabled or removed.".to_owned());
        }
        if auth.only_when_away {
            match query_idle_duration_ms() {
                Some(idle_ms) if (idle_ms / 1000) >= u64::from(auth.away_threshold_secs) => {}
                Some(_) => {
                    return Some(
                        "Power action cancelled: user returned before execution.".to_owned(),
                    );
                }
                None => {
                    return Some(
                        "Power action cancelled: unable to verify idle duration.".to_owned(),
                    );
                }
            }
        }
        let res = execute_post_alert_action(auth.action);
        drop(guard);
        res.err().map(|e| e.to_string())
    }
}

#[derive(Debug)]
pub(crate) struct PlusDeliveryJob {
    pub job_id: u64,
    pub config: Option<WebhookConfig>,
    pub notification: AlertNotification,
    pub is_test: bool,
    pub power_auth: Option<PowerActionAuth>,
}

#[derive(Debug)]
pub(crate) enum PlusEnqueueError {
    Full(Box<PlusDeliveryJob>),
    Disconnected,
}

#[derive(Debug)]
pub(crate) struct PlusDeliveryOutcome {
    pub job_id: u64,
    pub is_test: bool,
    pub webhook_result: Option<Result<WebhookDeliveryResult, String>>,
    pub post_action_error: Option<String>,
}

/// Bounded FIFO delivery queue for outbound webhook notifications and sequenced
/// post-alert power actions. Unlike `QueryWorker`, never coalesces or drops
/// side-effecting alerts and never runs power actions on the UI thread.
pub(crate) struct PlusDeliveryQueue {
    tx: mpsc::SyncSender<PlusDeliveryJob>,
    rx: mpsc::Receiver<PlusDeliveryOutcome>,
    gate: Arc<PowerActionGate>,
}

impl Drop for PlusDeliveryQueue {
    fn drop(&mut self) {
        self.gate.shutdown();
    }
}

impl PlusDeliveryQueue {
    pub(crate) fn start(notify: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let (tx, job_rx) = mpsc::sync_channel::<PlusDeliveryJob>(64);
        let (out_tx, rx) = mpsc::channel::<PlusDeliveryOutcome>();
        let gate = Arc::new(PowerActionGate::default());
        let worker_gate = Arc::clone(&gate);
        std::thread::Builder::new()
            .name("velt-plus-delivery".into())
            .spawn(move || {
                while let Ok(job) = job_rx.recv() {
                    let webhook_result = job.config.as_ref().map(|cfg| {
                        send_webhook_notification(cfg, &job.notification).map_err(|e| e.to_string())
                    });
                    let post_action_error = job
                        .power_auth
                        .as_ref()
                        .and_then(|auth| worker_gate.authorize_and_execute(auth));
                    let _ = out_tx.send(PlusDeliveryOutcome {
                        job_id: job.job_id,
                        is_test: job.is_test,
                        webhook_result,
                        post_action_error,
                    });
                    notify();
                }
            })?;
        Ok(Self { tx, rx, gate })
    }

    pub(crate) fn authorize_power_action(
        &self,
        rule: &AlertRule,
        action: PostAlertAction,
    ) -> Option<PowerActionAuth> {
        self.gate.authorize(rule, action)
    }

    pub(crate) fn invalidate_engine_power_actions(&self) {
        self.gate.invalidate_engine();
    }

    pub(crate) fn invalidate_rule_power_actions(&self, rule_id: u64) {
        self.gate.invalidate_rule(rule_id);
    }

    pub(crate) fn shutdown(&self) {
        self.gate.shutdown();
    }

    pub(crate) fn enqueue(&self, job: PlusDeliveryJob) -> Result<(), PlusEnqueueError> {
        self.tx.try_send(job).map_err(|e| match e {
            mpsc::TrySendError::Full(job) => PlusEnqueueError::Full(Box::new(job)),
            mpsc::TrySendError::Disconnected(_) => PlusEnqueueError::Disconnected,
        })
    }

    pub(crate) fn drain(&self) -> Vec<PlusDeliveryOutcome> {
        let mut out = Vec::new();
        while let Ok(item) = self.rx.try_recv() {
            out.push(item);
        }
        out
    }
}

const MAX_PENDING_DELIVERIES: usize = 64;
const MAX_ALERT_RULES: usize = 32;

fn plus_en() -> bool {
    velt_core::i18n::is_en()
}

fn plus_tr(en: &'static str, zh: &'static str) -> &'static str {
    if plus_en() { en } else { zh }
}

struct MemoryCommandDoneGuard {
    done: Arc<std::sync::atomic::AtomicU8>,
    bit: u8,
}

impl Drop for MemoryCommandDoneGuard {
    fn drop(&mut self) {
        self.done.fetch_or(self.bit, Ordering::AcqRel);
    }
}

fn flush_pending_deliveries(app: &mut VeltApp) {
    let Some(queue) = &app.plus_delivery_queue else {
        return;
    };
    while let Some(job) = app.plus_pending_deliveries.pop_front() {
        match queue.enqueue(job) {
            Ok(()) => {}
            Err(PlusEnqueueError::Full(job)) => {
                app.plus_pending_deliveries.push_front(*job);
                break;
            }
            Err(PlusEnqueueError::Disconnected) => {
                app.plus_pending_deliveries.clear();
                if let Some(ui) = &mut app.ui {
                    ui.plus.webhook_status = Some(
                        plus_tr(
                            "Notification worker is unavailable.",
                            "通知工作线程不可用。",
                        )
                        .to_owned(),
                    );
                }
                break;
            }
        }
    }
}

fn enqueue_or_buffer_delivery(app: &mut VeltApp, job: PlusDeliveryJob) {
    flush_pending_deliveries(app);
    // `tick_plus` reserves worst-case capacity (`enabled_rules`) before evaluating,
    // and we also enforce the hard bound here so `plus_pending_deliveries` can
    // never exceed `MAX_PENDING_DELIVERIES`.
    if !app.plus_pending_deliveries.is_empty() {
        if app.plus_pending_deliveries.len() < MAX_PENDING_DELIVERIES {
            app.plus_pending_deliveries.push_back(job);
            if let Some(ui) = &mut app.ui {
                ui.plus.webhook_status = Some(if plus_en() {
                    format!(
                        "Delivery queue busy; buffered {} pending notification(s).",
                        app.plus_pending_deliveries.len()
                    )
                } else {
                    format!(
                        "发送队列繁忙，已缓冲 {} 条待发送通知。",
                        app.plus_pending_deliveries.len()
                    )
                });
            }
        }
        return;
    }
    if let Some(queue) = &app.plus_delivery_queue {
        match queue.enqueue(job) {
            Ok(()) => {}
            Err(PlusEnqueueError::Full(job)) => {
                if app.plus_pending_deliveries.len() < MAX_PENDING_DELIVERIES {
                    app.plus_pending_deliveries.push_back(*job);
                    if let Some(ui) = &mut app.ui {
                        ui.plus.webhook_status = Some(
                            plus_tr(
                                "Delivery queue busy; notification buffered for automatic retry.",
                                "发送队列繁忙，通知已缓冲并将自动重试。",
                            )
                            .to_owned(),
                        );
                    }
                }
            }
            Err(PlusEnqueueError::Disconnected) => {
                if let Some(ui) = &mut app.ui {
                    ui.plus.webhook_status = Some(
                        plus_tr(
                            "Notification worker is unavailable.",
                            "通知工作线程不可用。",
                        )
                        .to_owned(),
                    );
                }
            }
        }
    } else if let Some(ui) = &mut app.ui {
        ui.plus.webhook_status = Some(
            plus_tr(
                "Notification worker is unavailable.",
                "通知工作线程不可用。",
            )
            .to_owned(),
        );
    }
}

fn post_action_priority(action: PostAlertAction) -> u8 {
    match action {
        PostAlertAction::None => 0,
        PostAlertAction::LockWorkstation => 1,
        PostAlertAction::Sleep => 2,
        PostAlertAction::Hibernate => 3,
        PostAlertAction::Shutdown => 4,
    }
}

/// Queries Disk S.M.A.R.T. health, preferring `VeltService` read-only IPC when available.
pub(crate) fn query_smart_prefer_service(drive_index: u32) -> DiskSmartHealth {
    let client = PlusClient::read_only();
    if let Ok(PlusResponse::DiskSmart(health)) =
        client.request(&PlusRequest::QueryDiskSmart { drive_index })
    {
        return health;
    }
    query_disk_smart_health(drive_index)
}

/// Background-friendly batch scan of process protection levels for visible rows.
pub(crate) fn scan_process_protections(
    targets: Vec<(u32, i64)>,
) -> Vec<(u32, i64, ProcessProtectionInfo)> {
    let mut out = Vec::with_capacity(targets.len());
    for (pid, create_time) in targets {
        let expected = (create_time > 0).then_some(create_time as u64);
        let direct = query_process_protection_for_instance(pid, expected);
        let prot = match direct {
            Ok(prot) => Some(prot),
            Err(CoreError::NotFound) => None,
            Err(_) => query_process_protection_prefer_service(pid, expected),
        };
        if let Some(prot) = prot
            && prot.is_protected()
        {
            out.push((pid, create_time, prot));
        }
    }
    out
}

/// Queries process PPL protection info for a verified `(pid, expected_create_time)` instance,
/// preferring `VeltService` read-only IPC and falling back to direct local query only when the
/// service pipe is absent.
pub(crate) fn query_process_protection_prefer_service(
    pid: u32,
    expected_create_time: Option<u64>,
) -> Option<ProcessProtectionInfo> {
    let client = PlusClient::read_only();
    match client.request(&PlusRequest::QueryProcessProtection {
        pid,
        expected_create_time,
    }) {
        Ok(PlusResponse::Protection(info)) => Some(info),
        Err(e) if is_service_absent_error(&e) => {
            query_process_protection_for_instance(pid, expected_create_time).ok()
        }
        _ => None,
    }
}

/// Lists process token privileges for a verified `(pid, expected_create_time)` instance,
/// preferring `VeltService` privileged IPC and falling back to direct local query only when
/// the service pipe is absent.
pub(crate) fn list_process_privileges_prefer_service(
    pid: u32,
    expected_create_time: Option<u64>,
) -> Vec<ProcessPrivilegeInfo> {
    let client = PlusClient::new();
    match client.request(&PlusRequest::ListProcessPrivileges {
        pid,
        expected_create_time,
    }) {
        Ok(PlusResponse::Privileges(list)) => list,
        Err(e) if is_service_absent_error(&e) || matches!(e, CoreError::AccessDenied) => {
            list_process_privileges_for_instance(pid, expected_create_time).unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

/// Executes system memory cleaning, routing privileged memory-list purges through
/// `VeltService` IPC when connected (eliminating UAC prompts) and falling back to
/// direct local execution ONLY when the service pipe is definitively absent
/// (`ERROR_FILE_NOT_FOUND`).
///
/// Returns `(report, service_pipe_state, all_targets_succeeded)`:
/// - `service_pipe_state`: `Some(true)` only when at least one privileged IPC command
///   succeeded cleanly with no pipe error, `Some(false)` when the privileged pipe was
///   absent/errored during a service-eligible clean, or `None` when no service commands
///   were attempted (no-op or file-cache-only clean).
/// - `all_targets_succeeded`: `true` only when at least one target was requested and
///   EVERY requested target succeeded without permission denial or error.
pub(crate) fn clean_system_memory_prefer_service(
    mode: MemoryCleanMode,
    targets: MemoryCleanTargets,
) -> (MemoryCleanReport, Option<bool>, bool) {
    let is_en = velt_core::i18n::is_en();
    let pct = |used: u64, total: u64| -> u8 {
        if total == 0 {
            0
        } else {
            ((used as f64 / total as f64) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8
        }
    };

    let mut cmds = Vec::new();
    if targets.modified_page_list {
        cmds.push(("ModifiedList", MemoryListCommand::FlushModifiedList));
    }
    if targets.standby_list {
        cmds.push(("StandbyList", MemoryListCommand::PurgeStandbyList));
    } else if targets.low_priority_standby {
        cmds.push((
            "LowPriorityStandby",
            MemoryListCommand::PurgeLowPriorityStandbyList,
        ));
    }
    if targets.combine_pages {
        cmds.push(("CombinePages", MemoryListCommand::CombinePhysicalMemory));
    }
    if targets.working_sets {
        cmds.push(("WorkingSets", MemoryListCommand::EmptyWorkingSets));
    }

    if cmds.is_empty() && !targets.system_file_cache {
        let ov = query_memory_overview();
        let p = pct(ov.phys_used_bytes, ov.phys_total_bytes);
        return (
            MemoryCleanReport {
                mode,
                before_used: ov.phys_used_bytes,
                after_used: ov.phys_used_bytes,
                freed_bytes: 0,
                before_pct: p,
                after_pct: p,
                elevated_needed: false,
                message: if is_en {
                    "No memory clean targets selected.".to_owned()
                } else {
                    "未选择任何内存清理目标。".to_owned()
                },
            },
            None,
            false,
        );
    }

    // File-cache-only clean runs locally and must not overwrite VeltService pipe status.
    if cmds.is_empty() {
        let before_ov = query_memory_overview();
        let before_used = before_ov.phys_used_bytes;
        let total_phys = before_ov.phys_total_bytes;
        let before_pct = pct(before_used, total_phys);
        return match flush_system_file_cache_result() {
            Ok(()) => {
                let after_ov = query_memory_overview();
                let after_used = after_ov.phys_used_bytes;
                let freed_bytes = before_used.saturating_sub(after_used);
                let after_pct = pct(after_used, total_phys);
                let mut message = String::from(if is_en {
                    "System file cache cleaned: net decrease "
                } else {
                    "已清理系统文件缓存，占用净减少 "
                });
                velt_core::write_freed_bytes(&mut message, freed_bytes);
                (
                    MemoryCleanReport {
                        mode,
                        before_used,
                        after_used,
                        freed_bytes,
                        before_pct,
                        after_pct,
                        elevated_needed: false,
                        message,
                    },
                    None,
                    true,
                )
            }
            Err(e) => {
                let denied = matches!(e, CoreError::AccessDenied);
                let mut message = if is_en {
                    format!("System file cache clean failed: {e}")
                } else {
                    format!("系统文件缓存清理失败：{e}")
                };
                if denied {
                    message.push_str(
                        velt_core::i18n::strings()
                            .app
                            .mem_clean_partial_admin_suffix,
                    );
                }
                (
                    MemoryCleanReport {
                        mode,
                        before_used,
                        after_used: before_used,
                        freed_bytes: 0,
                        before_pct,
                        after_pct: before_pct,
                        elevated_needed: denied,
                        message,
                    },
                    None,
                    false,
                )
            }
        };
    }

    let before_ov = query_memory_overview();
    let before_used = before_ov.phys_used_bytes;
    let total_phys = before_ov.phys_total_bytes;

    let mut succeeded_service_cmds = 0usize;
    let mut failed_targets: Vec<String> = Vec::new();
    let mut privilege_denied = false;
    let mut pipe_error = false;

    let client = PlusClient::new();
    let ping_ok = match client.request(&PlusRequest::Ping) {
        Ok(PlusResponse::Pong { .. }) => true,
        Err(e) if is_service_absent_error(&e) => {
            let (report, all_ok) = clean_system_memory_with_targets_status(mode, targets);
            return (report, Some(false), all_ok);
        }
        Ok(PlusResponse::Error { message, .. }) => {
            pipe_error = true;
            failed_targets.push(format!("VeltService ({message})"));
            false
        }
        Ok(_) => {
            pipe_error = true;
            failed_targets.push("VeltService (unexpected response)".to_owned());
            false
        }
        Err(e) => {
            pipe_error = true;
            if matches!(e, CoreError::AccessDenied) {
                privilege_denied = true;
            }
            failed_targets.push(format!("VeltService ({e})"));
            false
        }
    };

    if ping_ok {
        for (label, cmd) in &cmds {
            match client.request(&PlusRequest::ExecuteMemoryList(*cmd)) {
                Ok(PlusResponse::Ok) => {
                    succeeded_service_cmds += 1;
                }
                Err(e) if is_service_absent_error(&e) && succeeded_service_cmds == 0 => {
                    let (report, all_ok) = clean_system_memory_with_targets_status(mode, targets);
                    return (report, Some(false), all_ok);
                }
                Ok(PlusResponse::Error { message, .. }) => {
                    // Structured service error: pipe is healthy, only this command failed.
                    if message.contains("AccessDenied")
                        || message.contains("denied")
                        || message.contains("privilege")
                    {
                        privilege_denied = true;
                    }
                    failed_targets.push(format!("{label} ({message})"));
                }
                Ok(_) => {
                    pipe_error = true;
                    failed_targets.push(format!("{label} (unexpected response)"));
                }
                Err(e) => {
                    pipe_error = true;
                    if matches!(e, CoreError::AccessDenied) {
                        privilege_denied = true;
                    }
                    failed_targets.push(format!("{label} ({e})"));
                }
            }
        }
    }

    // Execute SystemFileCache independently when requested regardless of VeltService Ping/command outcome.
    let mut local_file_cache_ok = false;
    if targets.system_file_cache {
        match flush_system_file_cache_result() {
            Ok(()) => {
                local_file_cache_ok = true;
            }
            Err(e) => {
                if matches!(e, CoreError::AccessDenied) {
                    privilege_denied = true;
                }
                failed_targets.push(format!("SystemFileCache ({e})"));
            }
        }
    }

    let after_ov = query_memory_overview();
    let after_used = after_ov.phys_used_bytes;
    let freed_bytes = before_used.saturating_sub(after_used);
    let before_pct = pct(before_used, total_phys);
    let after_pct = pct(after_used, total_phys);

    let total_requested = cmds.len() + usize::from(targets.system_file_cache);
    let total_succeeded = succeeded_service_cmds + usize::from(local_file_cache_ok);
    // Transport health is decoupled from per-command success: a live Pong + structured Error
    // keeps `privileged_pipe_ok = true`, whereas transport/connection errors set it to `false`.
    let service_pipe_state = Some(ping_ok && !pipe_error);
    let all_succeeded =
        total_succeeded == total_requested && failed_targets.is_empty() && !privilege_denied;

    if total_succeeded == 0 {
        let detail = failed_targets.join(", ");
        let mut message = if is_en {
            format!("VeltService memory clean failed: {detail}")
        } else {
            format!("VeltService 内存清理失败：{detail}")
        };
        if privilege_denied {
            message.push_str(
                velt_core::i18n::strings()
                    .app
                    .mem_clean_partial_admin_suffix,
            );
        }
        return (
            MemoryCleanReport {
                mode,
                before_used,
                after_used: before_used,
                freed_bytes: 0,
                before_pct,
                after_pct: before_pct,
                elevated_needed: privilege_denied,
                message,
            },
            service_pipe_state,
            false,
        );
    }

    let mut message = String::new();
    if all_succeeded {
        message.push_str(if is_en {
            "Memory cleaned via VeltService: net decrease "
        } else {
            "已通过 VeltService 清理内存，占用净减少 "
        });
        velt_core::write_freed_bytes(&mut message, freed_bytes);
    } else {
        message.push_str(&if is_en {
            format!(
                "Memory partially cleaned ({total_succeeded}/{total_requested} targets): net decrease "
            )
        } else {
            format!("内存部分清理完成（{total_succeeded}/{total_requested} 项成功），占用净减少 ")
        });
        velt_core::write_freed_bytes(&mut message, freed_bytes);
        if !failed_targets.is_empty() {
            message.push_str(if is_en { "; failed: " } else { "；失败：" });
            message.push_str(&failed_targets.join(", "));
        }
    }
    if privilege_denied {
        message.push_str(
            velt_core::i18n::strings()
                .app
                .mem_clean_partial_admin_suffix,
        );
    }

    (
        MemoryCleanReport {
            mode,
            before_used,
            after_used,
            freed_bytes,
            before_pct,
            after_pct,
            elevated_needed: privilege_denied,
            message,
        },
        service_pipe_state,
        all_succeeded,
    )
}

fn is_service_absent_error(err: &CoreError) -> bool {
    matches!(err, CoreError::Win32(code) if *code == ERROR_FILE_NOT_FOUND.0)
}

const OLD_SERVICE_ETW_REJECTION: &str = "Read-only pipe only allows non-sensitive status queries";

/// Sends an ETW diagnostics request, falling back to the interactive service pipe when the
/// admin-only pipe refuses a non-elevated Velt+ process (`AccessDenied`). This makes ETW work
/// out of the box with an installed `VeltService` regardless of whether Velt runs elevated.
fn request_etw_service(req: &PlusRequest) -> Result<PlusResponse, CoreError> {
    match PlusClient::new().request(req) {
        Err(CoreError::AccessDenied) => PlusClient::read_only().request(req),
        other => other,
    }
}

fn map_etw_service_error(message: String) -> String {
    if message == OLD_SERVICE_ETW_REJECTION {
        plus_tr(
            "VeltService is outdated and rejected ETW over the interactive pipe. Reinstall or restart VeltService in Settings → System & Privileges.",
            "VeltService 版本过旧，尚未允许交互管道执行 ETW 诊断。请在设置 → 系统与权限中重新安装/启动 VeltService。",
        )
        .to_owned()
    } else {
        message
    }
}

pub(crate) fn run_etw_command(cmd: PlusEtwCmd) -> PlusEtwResult {
    match cmd {
        PlusEtwCmd::Start { flags } => {
            // Issue StartEtwDiag directly to VeltService and fall back to a local
            // direct session ONLY when the named pipe is definitively absent
            // (`ERROR_FILE_NOT_FOUND`). Any busy/timeout/broken-pipe error leaves
            // service state uncertain and must NOT start a second session.
            let req = PlusRequest::StartEtwDiag {
                flags,
                watchdog_timeout_ms: DEFAULT_WATCHDOG_TIMEOUT_MS,
            };
            match request_etw_service(&req) {
                Ok(PlusResponse::Ok) => PlusEtwResult::Started(Ok(EtwBackend::Service)),
                Ok(PlusResponse::Error { message, .. }) => {
                    PlusEtwResult::Started(Err(map_etw_service_error(message)))
                }
                Ok(_) => {
                    PlusEtwResult::Started(Err("Unexpected response from VeltService".to_owned()))
                }
                Err(e) if is_service_absent_error(&e) => {
                    let res = start_etw_diag(flags, DEFAULT_WATCHDOG_TIMEOUT_MS)
                        .map(|()| EtwBackend::Direct)
                        .map_err(|err| format_etw_start_error(&err));
                    PlusEtwResult::Started(res)
                }
                Err(e) => PlusEtwResult::Started(Err(format!(
                    "VeltService status uncertain (not falling back to local session): {e}"
                ))),
            }
        }
        PlusEtwCmd::Stop { backend } => match backend {
            EtwBackend::Service => match request_etw_service(&PlusRequest::StopEtwDiag) {
                Ok(PlusResponse::Ok) => PlusEtwResult::Stopped(Ok(())),
                Ok(PlusResponse::Error { message, .. }) => {
                    PlusEtwResult::Stopped(Err(map_etw_service_error(message)))
                }
                Ok(_) => {
                    PlusEtwResult::Stopped(Err("Unexpected response from VeltService".to_owned()))
                }
                Err(e) => PlusEtwResult::Stopped(Err(format!(
                    "Failed to stop VeltService ETW session: {e}"
                ))),
            },
            EtwBackend::Direct => {
                stop_etw_diag();
                PlusEtwResult::Stopped(Ok(()))
            }
        },
        PlusEtwCmd::Snapshot { backend } => match backend {
            EtwBackend::Service => match request_etw_service(&PlusRequest::SnapshotEtwDiag) {
                Ok(PlusResponse::EtwDiag(snap)) => PlusEtwResult::Snapshot(Ok(snap)),
                Ok(PlusResponse::Error { message, .. }) => {
                    PlusEtwResult::Snapshot(Err(map_etw_service_error(message)))
                }
                Ok(_) => {
                    PlusEtwResult::Snapshot(Err("Unexpected response from VeltService".to_owned()))
                }
                Err(e) => PlusEtwResult::Snapshot(Err(format!(
                    "Failed to read VeltService ETW snapshot: {e}"
                ))),
            },
            EtwBackend::Direct => PlusEtwResult::Snapshot(Ok(snapshot_etw_diag())),
        },
    }
}

pub(crate) fn run_audit_query(view: PlusAuditView) -> PlusAuditResult {
    match view {
        PlusAuditView::Drivers => {
            let client = PlusClient::new();
            let res = match client.request(&PlusRequest::EnumerateDrivers {
                verify_signatures: true,
            }) {
                Ok(PlusResponse::Drivers(list)) => Ok(list),
                Ok(PlusResponse::Error { message, .. }) => Err(message),
                Ok(_) => Err("Unexpected response from VeltService".to_owned()),
                Err(_) => enumerate_kernel_drivers(true).map_err(|e| e.to_string()),
            };
            PlusAuditResult::Drivers(res)
        }
        PlusAuditView::PoolTags => {
            let client = PlusClient::read_only();
            let res = match client.request(&PlusRequest::QueryPoolTags) {
                Ok(PlusResponse::PoolTags(list)) => Ok(list),
                Ok(PlusResponse::Error { message, .. }) => Err(message),
                Ok(_) => Err("Unexpected response from VeltService".to_owned()),
                Err(_) => query_pool_tags().map_err(|e| e.to_string()),
            };
            PlusAuditResult::PoolTags(res)
        }
        PlusAuditView::BigPools => {
            let client = PlusClient::new();
            let res = match client.request(&PlusRequest::QueryBigPools) {
                Ok(PlusResponse::BigPools(list)) => Ok(list),
                Ok(PlusResponse::Error { message, .. }) => Err(message),
                Ok(_) => Err("Unexpected response from VeltService".to_owned()),
                Err(_) => query_big_pools().map_err(|e| e.to_string()),
            };
            PlusAuditResult::BigPools(res)
        }
    }
}

pub(crate) fn run_sensor_probe() -> PlusSensorResult {
    let mut status = PlusServiceStatus::default();
    let ro = PlusClient::read_only();
    match ro.request(&PlusRequest::Ping) {
        Ok(PlusResponse::Pong {
            protocol_version, ..
        }) => {
            status.readonly_pipe_ok = true;
            status.protocol_version = Some(u32::from(protocol_version));
        }
        Err(e) => {
            status.last_error = Some(e.to_string());
        }
        _ => {}
    }

    let priv_client = PlusClient::new();
    if let Ok(PlusResponse::Pong {
        protocol_version, ..
    }) = priv_client.request(&PlusRequest::Ping)
    {
        status.privileged_pipe_ok = true;
        status.protocol_version = Some(u32::from(protocol_version));
        status.last_error = None;
    }

    let hardware = match ro.request(&PlusRequest::QueryHardwareSensors) {
        Ok(PlusResponse::HardwareSensors(snap)) => Ok(snap),
        Ok(PlusResponse::Error { message, .. }) => Err(message),
        Ok(_) => Err("Unexpected response from VeltService".to_owned()),
        Err(_) => Ok(query_hardware_sensors()),
    };

    PlusSensorResult {
        service_status: status,
        hardware,
    }
}

pub(crate) fn trigger_audit_refresh(app: &mut VeltApp) {
    let Some(worker) = &app.plus_audit_worker else {
        if let Some(ui) = &mut app.ui {
            ui.plus.audit_loading = false;
            ui.plus.audit_error = Some(
                plus_tr(
                    "Audit worker thread is unavailable.",
                    "审计工作线程不可用。",
                )
                .to_owned(),
            );
        }
        return;
    };
    let Some(ui) = &mut app.ui else { return };
    ui.plus.audit_loading = true;
    ui.plus.audit_error = None;
    let view = ui.plus.audit_view;
    if view == PlusAuditView::PoolTags {
        app.plus_last_pool_refresh = Some(std::time::Instant::now());
    }
    worker.request(view);
}

fn wait_updated_service_fingerprint() -> bool {
    let expected = velt_core::plus::current_executable_fingerprint();
    let client = PlusClient::read_only();
    for _ in 0..40 {
        if let Ok(PlusResponse::ServiceBuild { fingerprint }) =
            client.request(&PlusRequest::QueryServiceBuild)
            && expected.is_none_or(|wanted| wanted == fingerprint)
        {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    false
}

/// Startup hook: when an installed `VeltService` belongs to an older app build (or points
/// at an old executable path), update and restart it through a single UAC-elevated helper.
/// Returns `attempted == false` when no service is installed or it is already current, so
/// optional first-time installation stays in onboarding / settings.
pub(crate) fn run_startup_service_update(hwnd_raw: isize) -> PlusServiceUpdateResult {
    use crate::service::{ServiceUpdateStatus, service_update_status};
    let start_service = match service_update_status() {
        ServiceUpdateStatus::Stale { start_service } => start_service,
        _ => {
            return PlusServiceUpdateResult {
                attempted: false,
                message: None,
            };
        }
    };
    let is_en = velt_core::i18n::is_en();
    let svc_exe = match std::env::current_exe() {
        Ok(path) => path,
        Err(_) => {
            return PlusServiceUpdateResult {
                attempted: true,
                message: Some(if is_en {
                    "Cannot resolve the current velt.exe path for VeltService auto-update."
                        .to_owned()
                } else {
                    "无法定位当前 velt.exe 路径，VeltService 自动更新已取消。".to_owned()
                }),
            };
        }
    };
    let hwnd = (hwnd_raw != 0).then_some(HWND(hwnd_raw as *mut _));
    let args = if start_service {
        "--service-install --start"
    } else {
        "--service-install"
    };
    let res = velt_win32::run_elevated_exe_and_wait(hwnd, &svc_exe, args, 120_000);
    let message = match res {
        velt_win32::ElevatedHelperResult::Exited(0) => {
            let ready = !start_service || wait_updated_service_fingerprint();
            if ready {
                Some(if is_en {
                    "VeltService was updated automatically for this Velt version.".to_owned()
                } else {
                    "VeltService 已随本次 Velt 启动自动更新。".to_owned()
                })
            } else {
                Some(if is_en {
                    "VeltService was updated, but its new IPC endpoint did not respond in time."
                        .to_owned()
                } else {
                    "VeltService 已更新，但新的 IPC 管道未在预期时间内就绪。".to_owned()
                })
            }
        }
        velt_win32::ElevatedHelperResult::Cancelled => Some(if is_en {
            "VeltService auto-update was cancelled. Reinstall it in Settings → System & Privileges if needed."
                .to_owned()
        } else {
            "已取消 VeltService 自动更新；如需使用特权功能，请在设置 → 系统与权限中重新安装。"
                .to_owned()
        }),
        velt_win32::ElevatedHelperResult::TimedOut => Some(if is_en {
            "VeltService auto-update timed out.".to_owned()
        } else {
            "VeltService 自动更新超时。".to_owned()
        }),
        velt_win32::ElevatedHelperResult::Exited(code) => Some(if is_en {
            format!("VeltService auto-update failed (exit code {code}).")
        } else {
            format!("VeltService 自动更新失败（退出码 {code}）。")
        }),
        velt_win32::ElevatedHelperResult::WaitFailed(code) => {
            Some(elevated_result_read_failed(is_en, true, code))
        }
        velt_win32::ElevatedHelperResult::ExitCodeFailed(code) => {
            Some(elevated_result_read_failed(is_en, false, code))
        }
        velt_win32::ElevatedHelperResult::LaunchFailed(code) => Some(if is_en {
            format!("Failed to launch the elevated VeltService update helper (error {code}).")
        } else {
            format!("无法启动提权服务更新助手（错误码 {code}）。")
        }),
    };
    PlusServiceUpdateResult {
        attempted: true,
        message,
    }
}

pub(crate) fn trigger_sensors_refresh(app: &mut VeltApp) {
    let Some(worker) = &app.plus_sensor_worker else {
        if let Some(ui) = &mut app.ui {
            ui.plus.sensors_loading = false;
            ui.plus.sensors_error = Some(
                plus_tr(
                    "Hardware sensor worker thread is unavailable.",
                    "硬件传感器工作线程不可用。",
                )
                .to_owned(),
            );
        }
        return;
    };
    let Some(ui) = &mut app.ui else { return };
    ui.plus.sensors_loading = true;
    ui.plus.sensors_error = None;
    worker.request(());
}

pub(crate) fn on_enter_plus_tab(app: &mut VeltApp) {
    let Some(ui) = &app.ui else { return };
    let need_sensors = !ui.plus.sensors_loading
        && (ui.plus.hardware_sensors.is_none() || ui.plus.pawnio_status.is_none());
    // Pre-populate drivers list so the Kernel "驱动 (N)" tab shows the real count immediately.
    let need_audit = !ui.plus.audit_loading
        && match ui.plus.kernel_tab {
            PlusKernelTab::Latency | PlusKernelTab::Drivers => ui.plus.drivers.is_empty(),
            PlusKernelTab::Pools => ui.plus.pool_tags.is_empty(),
        };
    if need_sensors {
        trigger_sensors_refresh(app);
    }
    if need_audit {
        if let Some(ui) = &mut app.ui {
            ui.plus.audit_view = match ui.plus.kernel_tab {
                PlusKernelTab::Pools => PlusAuditView::PoolTags,
                PlusKernelTab::Latency | PlusKernelTab::Drivers => PlusAuditView::Drivers,
            };
        }
        trigger_audit_refresh(app);
    }
}

pub(crate) fn poll_plus_workers(app: &mut VeltApp) -> bool {
    let mut dirty = false;

    let memory_done = app.plus_memory_done.swap(0, Ordering::AcqRel);
    if memory_done != 0
        && let Some(ui) = &mut app.ui
    {
        dirty = true;
        for bit in 0..4u8 {
            if memory_done & (1u8 << bit) != 0 {
                ui.plus.memory_running[bit as usize] = false;
            }
        }
    }

    if let Some(scanned) = app
        .protection_worker
        .as_ref()
        .and_then(crate::worker::QueryWorker::take)
        && let Some(ui) = &mut app.ui
    {
        ui.protection_cache.clear();
        ui.protection_cache.reserve(scanned.len());
        for (pid, create_time, prot) in scanned {
            ui.protection_cache.insert((pid, create_time), prot);
        }
        dirty = true;
    }

    if let Some(etw_res) = app
        .plus_etw_worker
        .as_ref()
        .and_then(crate::worker::QueryWorker::take)
        && let Some(ui) = &mut app.ui
    {
        dirty = true;
        ui.plus.etw_busy = false;
        match etw_res {
            PlusEtwResult::Started(Ok(backend)) => {
                app.plus_etw_backend = Some(backend);
                ui.plus.reset_kernel_stats();
                ui.plus.etw_running = true;
                ui.plus.etw_error = None;
            }
            PlusEtwResult::Started(Err(e)) => {
                ui.plus.etw_running = false;
                ui.plus.etw_error = Some(e);
            }
            PlusEtwResult::Stopped(Ok(())) => {
                app.plus_etw_backend = None;
                ui.plus.etw_running = false;
                ui.plus.etw_error = None;
            }
            PlusEtwResult::Stopped(Err(e)) => {
                ui.plus.etw_error = Some(e);
            }
            PlusEtwResult::Snapshot(Ok(snap)) => {
                ui.plus.etw_running = snap.active;
                if !snap.active {
                    app.plus_etw_backend = None;
                }
                ui.plus.push_etw_snapshot(snap);
                ui.plus.etw_error = None;
            }
            PlusEtwResult::Snapshot(Err(e)) => {
                ui.plus.etw_error = Some(e);
            }
        }
    }

    if let Some(audit_res) = app
        .plus_audit_worker
        .as_ref()
        .and_then(crate::worker::QueryWorker::take)
        && let Some(ui) = &mut app.ui
    {
        dirty = true;
        ui.plus.audit_loading = false;
        match audit_res {
            PlusAuditResult::Drivers(Ok(list)) => {
                if ui.plus.kernel_selected_driver.is_none() {
                    let preferred = list
                        .iter()
                        .find(|d| {
                            matches!(
                                d.signature_status,
                                Some(
                                    velt_core::SignatureStatus::Unsigned
                                        | velt_core::SignatureStatus::Invalid(_)
                                )
                            )
                        })
                        .or_else(|| list.first());
                    ui.plus.kernel_selected_driver = preferred.map(|d| d.name.clone());
                }
                ui.plus.drivers = list;
                ui.plus.driver_file_digests.clear();
                app.plus_driver_digest_pending = None;
                if let Some(worker) = &app.plus_driver_digest_worker {
                    worker.cancel();
                }
                ui.plus.audit_error = None;
            }
            PlusAuditResult::Drivers(Err(e)) => ui.plus.audit_error = Some(e),
            PlusAuditResult::PoolTags(Ok(list)) => {
                ui.plus.record_pool_tags(list);
                ui.plus.audit_error = None;
            }
            PlusAuditResult::PoolTags(Err(e)) => ui.plus.audit_error = Some(e),
            PlusAuditResult::BigPools(Ok(mut list)) => {
                list.sort_unstable_by_key(|a| std::cmp::Reverse(a.size_bytes));
                ui.plus.big_pools = list;
                ui.plus.audit_error = None;
            }
            PlusAuditResult::BigPools(Err(e)) => ui.plus.audit_error = Some(e),
        }
    }

    if let Some((path, digest)) = app
        .plus_driver_digest_worker
        .as_ref()
        .and_then(crate::worker::QueryWorker::take)
    {
        app.plus_driver_digest_pending = None;
        if let Some(ui) = &mut app.ui {
            ui.plus.driver_file_digests.insert(path, digest);
            dirty = true;
        }
    }

    let primary_gpu = app
        .state
        .latest
        .as_ref()
        .and_then(|s| s.summary.gpus.first())
        .cloned();
    if let Some(sensor_res) = app
        .plus_sensor_worker
        .as_ref()
        .and_then(crate::worker::QueryWorker::take)
        && let Some(ui) = &mut app.ui
    {
        dirty = true;
        ui.plus.sensors_loading = false;
        ui.plus.service_status = sensor_res.service_status;
        match sensor_res.hardware {
            Ok(hw) => {
                let gpu_sensor = GpuSensorSummary::resolve(primary_gpu.as_ref(), &hw.vendor_gpus);
                ui.plus.gpu_sensor = gpu_sensor;
                {
                    let mut st = app.pill_shared.borrow_mut();
                    st.temp_celsius = gpu_sensor
                        .temperature_celsius
                        .and_then(|t| u32::try_from(t).ok());
                    st.power_watts = gpu_sensor.power_watts;
                    st.fan_rpm = gpu_sensor.fan_rpm;
                    st.fan_percent = gpu_sensor.fan_percent;
                }
                ui.plus.pawnio_status = Some(hw.pawnio.clone());
                ui.plus.hardware_sensors = Some(hw);
                ui.plus.sensors_error = None;
            }
            Err(e) => {
                ui.plus.sensors_error = Some(e);
            }
        }
    }

    if let Some(queue) = &app.plus_delivery_queue {
        let outcomes = queue.drain();
        if !outcomes.is_empty()
            && let Some(ui) = &mut app.ui
        {
            let is_en = plus_en();
            dirty = true;
            for outcome in outcomes {
                if app.plus_pending_test_job_id == Some(outcome.job_id) {
                    app.plus_pending_test_job_id = None;
                    ui.plus.webhook_testing = false;
                }
                if let Some(wh) = outcome.webhook_result {
                    match wh {
                        Ok(delivery) if delivery.succeeded => {
                            ui.plus.webhook_status = Some(format!(
                                "HTTP {} OK{}",
                                delivery.status_code,
                                if outcome.is_test {
                                    if is_en { " (Test)" } else { "（测试）" }
                                } else {
                                    ""
                                }
                            ));
                        }
                        Ok(delivery) => {
                            ui.plus.webhook_status = Some(format!(
                                "HTTP {} — {}",
                                delivery.status_code, delivery.response_preview
                            ));
                        }
                        Err(e) => {
                            ui.plus.webhook_status = Some(if is_en {
                                format!("Webhook error: {e}")
                            } else {
                                format!("Webhook 错误：{e}")
                            });
                        }
                    }
                }
                if let Some(pa_err) = outcome.post_action_error {
                    ui.show_toast(if is_en {
                        format!("Power action: {pa_err}")
                    } else {
                        format!("电源动作：{pa_err}")
                    });
                }
            }
        }
        flush_pending_deliveries(app);
    }

    match app.plus_service_accelerated.swap(0, Ordering::AcqRel) {
        1 => {
            if let Some(ui) = &mut app.ui {
                ui.plus.service_status.privileged_pipe_ok = false;
                dirty = true;
            }
        }
        2 => {
            if let Some(ui) = &mut app.ui {
                ui.plus.service_status.privileged_pipe_ok = true;
                dirty = true;
            }
        }
        _ => {}
    }

    if let Some(update_res) = app
        .plus_service_update_worker
        .as_ref()
        .and_then(crate::worker::QueryWorker::take)
        && update_res.attempted
    {
        dirty = true;
        if let Some(msg) = update_res.message
            && let Some(ui) = &mut app.ui
        {
            ui.show_toast(msg);
        }
        trigger_sensors_refresh(app);
    }

    if app.plus_service_refresh.swap(false, Ordering::AcqRel) {
        if let Some(ui) = &mut app.ui {
            ui.plus.service_busy = false;
        }
        trigger_sensors_refresh(app);
        dirty = true;
    }

    if app.plus_pawnio_refresh.swap(false, Ordering::AcqRel) {
        if let Some(ui) = &mut app.ui {
            ui.plus.pawnio_busy = false;
            ui.plus.pawnio_progress = None;
        }
        trigger_sensors_refresh(app);
        dirty = true;
    }

    if app.plus_detail_dirty.swap(false, Ordering::AcqRel) {
        app.refresh_selected_detail();
        dirty = true;
    }

    dirty
}

/// Runs on each periodic snapshot tick to refresh idle state, live ETW snapshots
/// (only while the window is visible), and Away-Mode alert rule evaluation.
pub(crate) fn tick_plus(
    app: &mut VeltApp,
    snap: &SystemSnapshot,
    cpu_pct: Option<f32>,
    mem_pct: f32,
) {
    let idle_ms = query_idle_duration_ms().unwrap_or(0);
    let idle_secs = idle_ms / 1000;
    let window_visible = app.hwnd.is_some_and(|h| {
        // SAFETY: `h` is the live main window HWND owned by `VeltApp` on the UI thread.
        unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() }
    });

    let (should_poll_etw, away_enabled, webhook_preset, webhook_url) = {
        let Some(ui) = &mut app.ui else { return };
        ui.plus.idle_ms = idle_ms;
        ui.plus.is_away = idle_secs >= ui.plus.away_threshold_secs;
        let poll_etw = window_visible
            && ui.active_tab == ActiveTab::Kernel
            && ui.plus.etw_running
            && !ui.plus.etw_busy;
        (
            poll_etw,
            ui.plus.away_enabled,
            ui.plus.webhook_preset,
            ui.plus.webhook_url.clone(),
        )
    };

    if should_poll_etw
        && let Some(backend) = app.plus_etw_backend
        && let Some(worker) = &app.plus_etw_worker
    {
        if let Some(ui) = &mut app.ui {
            ui.plus.etw_busy = true;
        }
        worker.request(PlusEtwCmd::Snapshot { backend });
    }

    let now_instant = std::time::Instant::now();
    // Keep each automatic sample at least three seconds after the previous request.
    let pool_refresh_due = app.plus_last_pool_refresh.is_none_or(|last| {
        now_instant.saturating_duration_since(last) >= std::time::Duration::from_secs(3)
    });
    if window_visible
        && pool_refresh_due
        && app.ui.as_ref().is_some_and(|u| {
            u.active_tab == ActiveTab::Kernel
                && u.plus.kernel_tab == PlusKernelTab::Pools
                && !u.plus.audit_loading
        })
    {
        if let Some(ui) = &mut app.ui {
            ui.plus.audit_view = PlusAuditView::PoolTags;
        }
        trigger_audit_refresh(app);
    }

    let now_secs = app.plus_start_instant.elapsed().as_secs();
    let sensor_refresh_due = app.plus_last_sensor_refresh.is_none_or(|last| {
        now_instant.saturating_duration_since(last) >= std::time::Duration::from_secs(3)
    });
    if cfg!(feature = "plus") && sensor_refresh_due {
        let hw_mask = velt_core::METRIC_TEMP | velt_core::METRIC_POWER | velt_core::METRIC_FAN;
        let widget_needs_hw = {
            let st = app.pill_shared.borrow();
            (st.settings.floating_pill_enabled
                && (st.settings.floating_pill_metrics.0 & hw_mask) != 0)
                || (st.settings.taskbar_display_enabled
                    && (st.settings.taskbar_display_metrics.0 & hw_mask) != 0)
        };
        let ui_needs_hw = app.ui.as_ref().is_some_and(|u| {
            !u.plus.sensors_loading
                && (widget_needs_hw
                    || (window_visible
                        && (matches!(u.active_tab, ActiveTab::Performance | ActiveTab::Settings)
                            || (matches!(u.active_tab, ActiveTab::Kernel)
                                && u.plus.hardware_sensors.is_none()))))
        });
        if ui_needs_hw {
            trigger_sensors_refresh(app);
            app.plus_last_sensor_refresh = Some(now_instant);
        }
    }

    let scan_due = app
        .plus_last_protection_scan
        .is_none_or(|last| last.elapsed() >= std::time::Duration::from_secs(5));
    if window_visible
        && scan_due
        && app
            .ui
            .as_ref()
            .is_some_and(|u| matches!(u.active_tab, ActiveTab::Processes))
        && let Some(worker) = &app.protection_worker
    {
        let targets: Vec<(u32, i64)> = snap
            .processes
            .iter()
            .filter(|p| p.create_time > 0)
            .take(512)
            .map(|p| (p.pid, p.create_time))
            .collect();
        if !targets.is_empty() {
            worker.request(targets);
            app.plus_last_protection_scan = Some(std::time::Instant::now());
        }
    }

    if !away_enabled || app.plus_alert_engine.rules().is_empty() {
        return;
    }

    let gpu_percent = snap
        .summary
        .gpus
        .iter()
        .map(|g| g.utilization_percent.clamp(0.0, 100.0).round() as u8)
        .max();
    let summary_max_temp = snap
        .summary
        .gpus
        .iter()
        .filter_map(|g| g.temp_celsius)
        .map(|t| t.min(i32::MAX as u32) as i32)
        .max();
    let vendor_max_temp = app
        .ui
        .as_ref()
        .and_then(|u| u.plus.hardware_sensors.as_ref())
        .and_then(|hw| {
            hw.vendor_gpus
                .iter()
                .flat_map(|g| [g.temperature_celsius, g.hotspot_celsius])
                .flatten()
                .filter(|t| (0..=150).contains(t))
                .max()
        });
    let max_temp_celsius = match (summary_max_temp, vendor_max_temp) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    let mut alive_processes = HashMap::with_capacity(snap.processes.len());
    for p in &snap.processes {
        let ct = (p.create_time > 0).then_some(p.create_time as u64);
        alive_processes.insert(p.pid, ct);
    }

    let sample = AlertTelemetrySample {
        now_secs,
        timestamp_unix: now_unix_secs(),
        idle_secs,
        cpu_percent: cpu_pct.map_or(100, |c| c.clamp(0.0, 100.0).round() as u8),
        gpu_percent,
        memory_percent: mem_pct.clamp(0.0, 100.0).round() as u8,
        max_temp_celsius,
        alive_processes,
    };

    // Flush any previously buffered alert deliveries now that slots may have freed up.
    flush_pending_deliveries(app);

    // Do not evaluate or consume one-shot alert rules if the delivery worker is
    // unavailable or the bounded retry buffer is already saturated.
    if app.plus_delivery_queue.is_none() {
        if let Some(ui) = &mut app.ui {
            ui.plus.webhook_status = Some(
                plus_tr(
                    "Alert delivery worker is unavailable; rules remain armed.",
                    "告警发送工作线程不可用；规则保持待命。",
                )
                .to_owned(),
            );
        }
        return;
    }
    let enabled_rules = app
        .plus_alert_engine
        .rules()
        .iter()
        .filter(|r| r.enabled)
        .count();
    if enabled_rules == 0 {
        return;
    }
    if app
        .plus_pending_deliveries
        .len()
        .saturating_add(enabled_rules)
        > MAX_PENDING_DELIVERIES
    {
        if let Some(ui) = &mut app.ui {
            ui.plus.webhook_status = Some(
                plus_tr(
                    "Delivery queue full; waiting for pending alerts to drain before evaluating new triggers.",
                    "发送队列已满，等待待发送告警清空后再评估新触发。",
                )
                .to_owned(),
            );
        }
        return;
    }

    let triggered = app
        .plus_alert_engine
        .evaluate_with_cpu_ready(&sample, cpu_pct.is_some());
    if triggered.is_empty() {
        return;
    }

    // Coalesce post-alert power actions across this tick so at most one action executes,
    // strictly after outbound webhook notifications have completed on the delivery thread,
    // bound to the originating rule's revocable authorization token.
    let mut coalesced_action = PostAlertAction::None;
    let mut coalesced_rule_id: Option<u64> = None;
    for alert in &triggered {
        if post_action_priority(alert.post_action) > post_action_priority(coalesced_action) {
            coalesced_action = alert.post_action;
            coalesced_rule_id = Some(alert.rule_id);
        }
    }
    let coalesced_power_auth = coalesced_rule_id.and_then(|rid| {
        let rule = app.plus_alert_engine.rules().iter().find(|r| r.id == rid)?;
        app.plus_delivery_queue
            .as_ref()?
            .authorize_power_action(rule, coalesced_action)
    });

    let trimmed_url = webhook_url.trim();
    let webhook_cfg = (!trimmed_url.is_empty()).then(|| WebhookConfig {
        preset: webhook_preset,
        url: trimmed_url.to_owned(),
        bearer_token: None,
        target_id: None,
        allow_insecure_http: trimmed_url.starts_with("http://"),
    });

    let last_idx = triggered.len().saturating_sub(1);
    for (idx, alert) in triggered.into_iter().enumerate() {
        let power_auth_for_job = if idx == last_idx {
            coalesced_power_auth.clone()
        } else {
            None
        };
        let notification = alert.notification.clone();

        if let Some(ui) = &mut app.ui {
            if ui.plus.triggered_alerts.len() >= 64 {
                ui.plus.triggered_alerts.remove(0);
            }
            ui.plus.triggered_alerts.push(alert);
            ui.plus.alert_rules = app.plus_alert_engine.rules().to_vec();
        }

        if webhook_cfg.is_some() || power_auth_for_job.is_some() {
            app.plus_next_delivery_id = app.plus_next_delivery_id.wrapping_add(1).max(1);
            let job_id = app.plus_next_delivery_id;
            enqueue_or_buffer_delivery(
                app,
                PlusDeliveryJob {
                    job_id,
                    config: webhook_cfg.clone(),
                    notification,
                    is_test: false,
                    power_auth: power_auth_for_job,
                },
            );
        }
    }
}

pub(crate) fn handle(app: &mut VeltApp, hwnd: HWND, action: &UiAction) -> Option<DispatchFlow> {
    match action {
        UiAction::PlusSelectSection(sec) => {
            let sec = *sec;
            if let Some(ui) = &mut app.ui {
                ui.plus.section = sec;
                ui.reset_scroll();
            }
            match sec {
                PlusSection::KernelAudit => {
                    let empty = app.ui.as_ref().is_some_and(|u| match u.plus.audit_view {
                        PlusAuditView::Drivers => u.plus.drivers.is_empty(),
                        PlusAuditView::PoolTags => u.plus.pool_tags.is_empty(),
                        PlusAuditView::BigPools => u.plus.big_pools.is_empty(),
                    });
                    if empty {
                        trigger_audit_refresh(app);
                    }
                }
                PlusSection::Sensors
                    if app
                        .ui
                        .as_ref()
                        .is_some_and(|u| u.plus.hardware_sensors.is_none()) =>
                {
                    trigger_sensors_refresh(app);
                }
                _ => {}
            }
            Some(DispatchFlow::Continue)
        }
        &UiAction::PlusSelectKernelTab(tab) => {
            let need_refresh = if let Some(ui) = &mut app.ui {
                ui.plus.kernel_tab = tab;
                ui.plus.clear_kernel_event_hover();
                ui.plus.kernel_driver_detail_open = false;
                ui.plus.reset_kernel_driver_detail_scroll();
                ui.reset_scroll();
                match tab {
                    PlusKernelTab::Latency => {
                        ui.plus.section = PlusSection::EtwDiag;
                        false
                    }
                    PlusKernelTab::Drivers => {
                        ui.plus.section = PlusSection::KernelAudit;
                        ui.plus.audit_view = PlusAuditView::Drivers;
                        ui.plus.drivers.is_empty()
                    }
                    PlusKernelTab::Pools => {
                        ui.plus.section = PlusSection::KernelAudit;
                        ui.plus.audit_view = PlusAuditView::PoolTags;
                        ui.plus.pool_tags.is_empty()
                    }
                }
            } else {
                false
            };
            if need_refresh {
                trigger_audit_refresh(app);
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusResetKernelStats => {
            let poll_now = if let Some(ui) = &mut app.ui {
                ui.plus.reset_kernel_stats();
                ui.plus.etw_running && !ui.plus.etw_busy
            } else {
                false
            };
            if poll_now
                && let Some(backend) = app.plus_etw_backend
                && let Some(worker) = &app.plus_etw_worker
            {
                if let Some(ui) = &mut app.ui {
                    ui.plus.etw_busy = true;
                }
                worker.request(PlusEtwCmd::Snapshot { backend });
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusPinKernelSample(pin) => {
            if let Some(ui) = &mut app.ui {
                ui.plus.pin_kernel_sample(*pin);
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusToggleKernelEvents => {
            if let Some(ui) = &mut app.ui {
                ui.plus.kernel_events_expanded = !ui.plus.kernel_events_expanded;
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusFocusKernelDriver(drv) => {
            if let Some(ui) = &mut app.ui {
                if ui.plus.kernel_tab != PlusKernelTab::Latency && drv.is_some() {
                    ui.plus.kernel_tab = PlusKernelTab::Latency;
                    ui.plus.section = PlusSection::EtwDiag;
                    ui.plus.kernel_focus_driver = drv.clone();
                    ui.reset_scroll();
                } else if ui.plus.kernel_focus_driver.as_deref() == drv.as_deref() {
                    ui.plus.kernel_focus_driver = None;
                } else {
                    ui.plus.kernel_focus_driver = drv.clone();
                }
            }
            Some(DispatchFlow::Continue)
        }
        &UiAction::PlusSetKernelLatencyGroup(by_proc) => {
            if let Some(ui) = &mut app.ui {
                ui.plus.kernel_latency_by_process = by_proc;
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusSelectKernelDriver(name) => {
            if let Some(ui) = &mut app.ui {
                ui.plus.kernel_selected_driver = Some(name.clone());
                if !ui.plus.kernel_driver_detail_open {
                    ui.plus.kernel_driver_list_offset = ui.kernel_body_scroll_offset();
                }
                ui.plus.kernel_driver_detail_open = true;
                ui.plus.reset_kernel_driver_detail_scroll();
                if ui.plus.kernel_tab != PlusKernelTab::Drivers {
                    ui.plus.kernel_tab = PlusKernelTab::Drivers;
                    ui.plus.section = PlusSection::KernelAudit;
                    ui.plus.audit_view = PlusAuditView::Drivers;
                    ui.plus.kernel_driver_reveal_selection = true;
                    ui.reset_scroll();
                }
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusCloseKernelDriver => {
            if let Some(ui) = &mut app.ui {
                ui.close_kernel_driver_detail();
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusSortKernelDrivers => {
            if let Some(ui) = &mut app.ui {
                ui.plus.toggle_kernel_driver_sort();
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusClearDriverSearch => {
            if let Some(ui) = &mut app.ui {
                ui.plus.driver_search.clear();
                ui.reset_input_state(velt_ui::FocusedInput::PlusDriverSearch);
                ui.plus.kernel_driver_reveal_selection = true;
                ui.reset_scroll();
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusFocusDriverSearch => Some(DispatchFlow::Continue),
        UiAction::PlusTogglePoolGrowingOnly => {
            if let Some(ui) = &mut app.ui {
                ui.plus.pool_growing_only = !ui.plus.pool_growing_only;
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusTogglePoolTag(tag) => {
            if let Some(ui) = &mut app.ui {
                ui.plus.kernel_open_pool = if ui.plus.kernel_open_pool.as_ref() == Some(tag) {
                    None
                } else {
                    Some(tag.clone())
                };
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusCopyKernelText(text) => {
            let ok = !text.is_empty() && app.write_input_clipboard(hwnd, text);
            if let Some(ui) = &mut app.ui {
                ui.show_toast(if ok {
                    plus_tr("Copied", "已复制").to_owned()
                } else {
                    plus_tr("Copy failed", "复制失败").to_owned()
                });
            }
            Some(DispatchFlow::Continue)
        }
        &UiAction::PlusJumpToProcess(pid) => {
            if let Some(ui) = &mut app.ui {
                ui.active_tab = ActiveTab::Processes;
                ui.reset_scroll();
            }
            app.state.select_process(pid);
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusToggleEtw => {
            let Some(worker) = &app.plus_etw_worker else {
                if let Some(ui) = &mut app.ui {
                    ui.plus.etw_error = Some(
                        plus_tr("ETW worker thread is unavailable.", "ETW 工作线程不可用。")
                            .to_owned(),
                    );
                }
                return Some(DispatchFlow::Continue);
            };
            let cmd = if let Some(ui) = &mut app.ui {
                if ui.plus.etw_busy {
                    return Some(DispatchFlow::Continue);
                }
                ui.plus.etw_busy = true;
                ui.plus.etw_error = None;
                if ui.plus.etw_running {
                    let backend = app.plus_etw_backend.unwrap_or(EtwBackend::Direct);
                    PlusEtwCmd::Stop { backend }
                } else {
                    PlusEtwCmd::Start {
                        flags: ui.plus.etw_flags,
                    }
                }
            } else {
                return Some(DispatchFlow::Continue);
            };
            worker.request(cmd);
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusRefreshEtw => {
            let Some(worker) = &app.plus_etw_worker else {
                if let Some(ui) = &mut app.ui {
                    ui.plus.etw_error = Some(
                        plus_tr("ETW worker thread is unavailable.", "ETW 工作线程不可用。")
                            .to_owned(),
                    );
                }
                return Some(DispatchFlow::Continue);
            };
            let backend = app.plus_etw_backend.unwrap_or(EtwBackend::Direct);
            if let Some(ui) = &mut app.ui {
                if ui.plus.etw_busy || !ui.plus.etw_running {
                    return Some(DispatchFlow::Continue);
                }
                ui.plus.etw_busy = true;
            }
            worker.request(PlusEtwCmd::Snapshot { backend });
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusToggleEtwFlag(flag) => {
            if let Some(ui) = &mut app.ui {
                let next = ui.plus.etw_flags ^ flag;
                if next != 0 {
                    ui.plus.etw_flags = next;
                }
            }
            Some(DispatchFlow::Continue)
        }
        &UiAction::PlusSelectEtwView(view) => {
            if let Some(ui) = &mut app.ui {
                ui.plus.etw_view = view;
            }
            Some(DispatchFlow::Continue)
        }
        &UiAction::PlusSelectAuditView(view) => {
            let need_refresh = if let Some(ui) = &mut app.ui {
                ui.plus.audit_view = view;
                ui.reset_scroll();
                match view {
                    PlusAuditView::Drivers => ui.plus.drivers.is_empty(),
                    PlusAuditView::PoolTags => ui.plus.pool_tags.is_empty(),
                    PlusAuditView::BigPools => ui.plus.big_pools.is_empty(),
                }
            } else {
                false
            };
            if need_refresh {
                trigger_audit_refresh(app);
            }
            Some(DispatchFlow::Continue)
        }
        &UiAction::PlusSelectDriverFilter(flt) => {
            if let Some(ui) = &mut app.ui {
                ui.plus.driver_filter = flt;
                ui.plus.kernel_driver_reveal_selection = true;
                ui.reset_scroll();
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusRefreshAudit => {
            trigger_audit_refresh(app);
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusRefreshSensors => {
            trigger_sensors_refresh(app);
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusToggleAwayEngine => {
            app.plus_alert_engine.reset_condition_states();
            let wants_enable = app.ui.as_ref().is_some_and(|u| !u.plus.away_enabled);
            if wants_enable && app.plus_delivery_queue.is_none() {
                if let Some(ui) = &mut app.ui {
                    ui.plus.webhook_status = Some(
                        plus_tr(
                            "Cannot enable away alerts: delivery worker is unavailable.",
                            "无法启用离开告警：发送工作线程不可用。",
                        )
                        .to_owned(),
                    );
                    ui.show_toast(plus_tr(
                        "Alert delivery worker is unavailable.",
                        "告警发送工作线程不可用。",
                    ));
                }
                return Some(DispatchFlow::Continue);
            }
            let now_enabled = if let Some(ui) = &mut app.ui {
                ui.plus.away_enabled = !ui.plus.away_enabled;
                ui.plus.away_enabled
            } else {
                false
            };
            if !now_enabled && let Some(queue) = &app.plus_delivery_queue {
                queue.invalidate_engine_power_actions();
            }
            save_plus_alerts_config(app);
            Some(DispatchFlow::Continue)
        }
        &UiAction::PlusSetAwayThreshold(secs) => {
            if let Some(ui) = &mut app.ui {
                ui.plus.away_threshold_secs = secs;
                ui.plus.is_away = (ui.plus.idle_ms / 1000) >= secs;
            }
            app.plus_alert_engine
                .set_all_away_thresholds(secs.min(u32::MAX as u64) as u32);
            if let Some(ui) = &mut app.ui {
                ui.plus.alert_rules = app.plus_alert_engine.rules().to_vec();
            }
            save_plus_alerts_config(app);
            Some(DispatchFlow::Continue)
        }
        &UiAction::PlusSelectWebhookPreset(preset) => {
            if let Some(ui) = &mut app.ui {
                ui.plus.webhook_preset = preset;
            }
            save_plus_alerts_config(app);
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusFocusWebhookUrl | UiAction::PlusFocusRuleTarget => {
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusTestWebhook => {
            save_plus_alerts_config(app);
            let Some(queue) = &app.plus_delivery_queue else {
                if let Some(ui) = &mut app.ui {
                    ui.plus.webhook_status = Some(
                        plus_tr(
                            "Notification worker is unavailable.",
                            "通知工作线程不可用。",
                        )
                        .to_owned(),
                    );
                }
                return Some(DispatchFlow::Continue);
            };
            let (url, preset) = {
                let Some(ui) = &mut app.ui else {
                    return Some(DispatchFlow::Continue);
                };
                if ui.plus.webhook_testing {
                    return Some(DispatchFlow::Continue);
                }
                let url = ui.plus.webhook_url.trim().to_owned();
                if url.is_empty() {
                    ui.plus.webhook_status = Some(
                        plus_tr(
                            "Please enter a webhook URL first.",
                            "请先输入 Webhook 地址。",
                        )
                        .to_owned(),
                    );
                    return Some(DispatchFlow::Continue);
                }
                (url, ui.plus.webhook_preset)
            };
            app.plus_next_delivery_id = app.plus_next_delivery_id.wrapping_add(1).max(1);
            let job_id = app.plus_next_delivery_id;
            let allow_http = url.starts_with("http://");
            match queue.enqueue(PlusDeliveryJob {
                job_id,
                config: Some(WebhookConfig {
                    preset,
                    url,
                    bearer_token: None,
                    target_id: None,
                    allow_insecure_http: allow_http,
                }),
                notification: AlertNotification {
                    title: "Velt+ Test Notification".to_owned(),
                    message: "Webhook delivery verified successfully from Velt+.".to_owned(),
                    severity: AlertSeverity::Info,
                    timestamp_unix: now_unix_secs(),
                },
                is_test: true,
                power_auth: None,
            }) {
                Ok(()) => {
                    app.plus_pending_test_job_id = Some(job_id);
                    if let Some(ui) = &mut app.ui {
                        ui.plus.webhook_testing = true;
                        ui.plus.webhook_status = Some(
                            plus_tr("Sending test notification...", "正在发送测试通知…").to_owned(),
                        );
                    }
                }
                Err(PlusEnqueueError::Full(_)) => {
                    if let Some(ui) = &mut app.ui {
                        ui.plus.webhook_status = Some(
                            plus_tr(
                                "Notification queue is full; try again shortly.",
                                "通知队列已满，请稍后重试。",
                            )
                            .to_owned(),
                        );
                    }
                }
                Err(PlusEnqueueError::Disconnected) => {
                    if let Some(ui) = &mut app.ui {
                        ui.plus.webhook_status = Some(
                            plus_tr(
                                "Notification worker is unavailable.",
                                "通知工作线程不可用。",
                            )
                            .to_owned(),
                        );
                    }
                }
            }
            Some(DispatchFlow::Continue)
        }
        &UiAction::PlusSelectRuleKind(kind) => {
            if let Some(ui) = &mut app.ui {
                ui.plus.rule_draft_kind = kind;
            }
            Some(DispatchFlow::Continue)
        }
        &UiAction::PlusSelectPostAction(act) => {
            if let Some(ui) = &mut app.ui {
                ui.plus.rule_draft_action = act;
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusAddAlertRule => {
            if app.plus_alert_engine.rules().len() >= MAX_ALERT_RULES {
                if let Some(ui) = &mut app.ui {
                    ui.show_toast(plus_tr(
                        "Maximum of 32 alert rules reached; remove an existing rule first.",
                        "告警规则已达上限 32 条，请先删除已有规则。",
                    ));
                }
                return Some(DispatchFlow::Continue);
            }
            let (kind_draft, target_raw, post_action, away_threshold) = {
                let Some(ui) = &app.ui else {
                    return Some(DispatchFlow::Continue);
                };
                (
                    ui.plus.rule_draft_kind,
                    ui.plus.rule_draft_target.trim().to_owned(),
                    ui.plus.rule_draft_action,
                    ui.plus.away_threshold_secs.min(u32::MAX as u64) as u32,
                )
            };
            if target_raw.is_empty() {
                if let Some(ui) = &mut app.ui {
                    ui.show_toast(plus_tr(
                        "Please enter a target process or threshold.",
                        "请输入目标进程或阈值。",
                    ));
                }
                return Some(DispatchFlow::Continue);
            }

            let rule_kind = match kind_draft {
                PlusRuleDraftKind::ProcessExit => {
                    let matched = if let Ok(pid) = target_raw.parse::<u32>() {
                        app.state.latest.as_ref().and_then(|s| {
                            s.processes.iter().find(|p| p.pid == pid).map(|p| {
                                (
                                    p.pid,
                                    p.name.clone(),
                                    (p.create_time > 0).then_some(p.create_time as u64),
                                )
                            })
                        })
                    } else {
                        let needle = target_raw.to_ascii_lowercase();
                        app.state.latest.as_ref().and_then(|s| {
                            s.processes
                                .iter()
                                .find(|p| p.name.to_ascii_lowercase() == needle)
                                .map(|p| {
                                    (
                                        p.pid,
                                        p.name.clone(),
                                        (p.create_time > 0).then_some(p.create_time as u64),
                                    )
                                })
                        })
                    };
                    let Some((pid, name, ct)) = matched else {
                        if let Some(ui) = &mut app.ui {
                            ui.show_toast(plus_tr(
                                "Process not currently running (enter an active process name or PID).",
                                "该进程当前未运行（请输入活动进程名或 PID）。",
                            ));
                        }
                        return Some(DispatchFlow::Continue);
                    };
                    if post_action != PostAlertAction::None && ct.is_none() {
                        if let Some(ui) = &mut app.ui {
                            ui.show_toast(plus_tr(
                                "Cannot bind power action without verified process creation time.",
                                "无法在缺少已验证进程创建时间的情况下绑定电源动作。",
                            ));
                        }
                        return Some(DispatchFlow::Continue);
                    }
                    AlertRuleKind::ProcessExit {
                        pid,
                        expected_create_time: ct,
                        process_name: name,
                    }
                }
                PlusRuleDraftKind::LowLoad => {
                    let Ok(val) = target_raw.parse::<u8>() else {
                        if let Some(ui) = &mut app.ui {
                            ui.show_toast(plus_tr(
                                "Invalid CPU % threshold (0-100).",
                                "CPU 阈值无效（0-100）。",
                            ));
                        }
                        return Some(DispatchFlow::Continue);
                    };
                    AlertRuleKind::LowLoadSustained {
                        max_cpu_percent: val.min(100),
                        max_gpu_percent: None,
                        sustained_secs: 60,
                    }
                }
                PlusRuleDraftKind::HighTemp => {
                    let Ok(val) = target_raw.parse::<i32>() else {
                        if let Some(ui) = &mut app.ui {
                            ui.show_toast(plus_tr(
                                "Invalid temperature °C threshold.",
                                "温度阈值无效。",
                            ));
                        }
                        return Some(DispatchFlow::Continue);
                    };
                    AlertRuleKind::HighTemperatureSustained {
                        min_temp_celsius: val.clamp(30, 125),
                        sustained_secs: 15,
                    }
                }
                PlusRuleDraftKind::HighMemory => {
                    let Ok(val) = target_raw.parse::<u8>() else {
                        if let Some(ui) = &mut app.ui {
                            ui.show_toast(plus_tr(
                                "Invalid memory % threshold (1-100).",
                                "内存阈值无效（1-100）。",
                            ));
                        }
                        return Some(DispatchFlow::Continue);
                    };
                    AlertRuleKind::HighMemorySustained {
                        min_memory_percent: val.clamp(1, 100),
                        sustained_secs: 15,
                    }
                }
            };

            app.plus_next_rule_id = app.plus_next_rule_id.wrapping_add(1).max(1);
            let id = app.plus_next_rule_id;
            let is_process_exit = matches!(rule_kind, AlertRuleKind::ProcessExit { .. });
            let is_one_shot =
                is_process_exit || matches!(rule_kind, AlertRuleKind::LowLoadSustained { .. });
            let rule = AlertRule {
                id,
                name: format!("Rule #{id}"),
                enabled: true,
                kind: rule_kind,
                severity: if post_action == PostAlertAction::Shutdown {
                    AlertSeverity::Critical
                } else {
                    AlertSeverity::Warning
                },
                only_when_away: true,
                away_threshold_secs: away_threshold,
                cooldown_secs: 300,
                one_shot: is_one_shot,
                post_action,
            };
            app.plus_alert_engine.upsert_rule(rule);
            if is_process_exit {
                // We just verified this exact live instance in `app.state.latest`.
                app.plus_alert_engine.mark_process_observed_alive(id);
            }
            if let Some(ui) = &mut app.ui {
                ui.plus.alert_rules = app.plus_alert_engine.rules().to_vec();
                ui.plus.rule_draft_target.clear();
                if app.plus_delivery_queue.is_some() {
                    ui.plus.away_enabled = true;
                } else {
                    ui.plus.webhook_status = Some(
                        plus_tr(
                            "Rule saved, but alert delivery worker is unavailable.",
                            "规则已保存，但告警发送工作线程不可用。",
                        )
                        .to_owned(),
                    );
                }
            }
            save_plus_alerts_config(app);
            Some(DispatchFlow::Continue)
        }
        &UiAction::PlusToggleAlertRule(id) => {
            let currently_enabled = app
                .plus_alert_engine
                .rules()
                .iter()
                .find(|r| r.id == id)
                .map(|r| r.enabled);
            if let Some(was_enabled) = currently_enabled {
                let new_enabled = !was_enabled;
                if let Some(updated) = app.plus_alert_engine.set_rule_enabled(id, new_enabled) {
                    if !new_enabled {
                        if let Some(queue) = &app.plus_delivery_queue {
                            queue.invalidate_rule_power_actions(id);
                        }
                    } else if let AlertRuleKind::ProcessExit {
                        pid,
                        expected_create_time,
                        ..
                    } = updated.kind
                    {
                        let still_alive = app.state.latest.as_ref().is_some_and(|s| {
                            s.processes.iter().any(|p| {
                                p.pid == pid
                                    && match expected_create_time {
                                        Some(exp) => {
                                            p.create_time > 0 && p.create_time as u64 == exp
                                        }
                                        None => true,
                                    }
                            })
                        });
                        if still_alive {
                            app.plus_alert_engine.mark_process_observed_alive(id);
                        }
                    }
                }
                if let Some(ui) = &mut app.ui {
                    ui.plus.alert_rules = app.plus_alert_engine.rules().to_vec();
                }
                save_plus_alerts_config(app);
            }
            Some(DispatchFlow::Continue)
        }
        &UiAction::PlusRemoveAlertRule(id) => {
            if let Some(queue) = &app.plus_delivery_queue {
                queue.invalidate_rule_power_actions(id);
            }
            app.plus_alert_engine.remove_rule(id);
            if let Some(ui) = &mut app.ui {
                ui.plus.alert_rules = app.plus_alert_engine.rules().to_vec();
            }
            save_plus_alerts_config(app);
            Some(DispatchFlow::Continue)
        }
        &UiAction::PlusForceCloseHandle(
            pid,
            create_time,
            handle_value,
            object_address,
            object_type_index,
        ) => {
            if let Some(ui) = &mut app.ui {
                ui.plus.pending_force_close = None;
            }
            if create_time <= 0 || object_address == 0 {
                if let Some(ui) = &mut app.ui {
                    ui.show_toast(plus_tr(
                        "Cannot close handle without verified process and kernel object identity.",
                        "缺少已验证的进程与内核对象标识，无法关闭句柄。",
                    ));
                }
                return Some(DispatchFlow::Continue);
            }
            let is_en = plus_en();
            let detail_dirty = Arc::clone(&app.plus_detail_dirty);
            let expected_ct = create_time as u64;
            app.run_task(move || {
                let client = PlusClient::new();
                let req = PlusRequest::CloseRemoteHandle {
                    pid,
                    handle_value,
                    expected_create_time: expected_ct,
                    expected_object_address: object_address,
                    expected_object_type_index: object_type_index,
                };
                let res = match client.request(&req) {
                    Ok(PlusResponse::Ok) => Ok(()),
                    Ok(PlusResponse::Error { message, .. }) => Err(message),
                    Ok(_) => Err("Unexpected response from VeltService".to_owned()),
                    Err(e) if is_service_absent_error(&e) => close_remote_handle(
                        pid,
                        handle_value,
                        expected_ct,
                        object_address,
                        object_type_index,
                    )
                    .map_err(|err| err.to_string()),
                    Err(e) => Err(format!("VeltService close-handle error: {e}")),
                };
                match res {
                    Ok(()) => {
                        detail_dirty.store(true, Ordering::Release);
                        if is_en {
                            format!("Closed handle 0x{handle_value:X} in PID {pid}.")
                        } else {
                            format!("已关闭 PID {pid} 中的句柄 0x{handle_value:X}。")
                        }
                    }
                    Err(err) => {
                        if is_en {
                            format!("Failed to close handle 0x{handle_value:X}: {err}")
                        } else {
                            format!("关闭句柄 0x{handle_value:X} 失败：{err}")
                        }
                    }
                }
            });
            Some(DispatchFlow::Continue)
        }
        &UiAction::PlusToggleProcessPrivilege(pid, create_time, ref name, enabled) => {
            if create_time <= 0 {
                if let Some(ui) = &mut app.ui {
                    ui.show_toast(plus_tr(
                        "Cannot modify privilege without verified process creation time.",
                        "缺少已验证的进程创建时间，无法修改特权。",
                    ));
                }
                return Some(DispatchFlow::Continue);
            }
            let is_en = plus_en();
            let priv_name = name.to_string();
            let expected_ct = create_time as u64;
            let detail_dirty = Arc::clone(&app.plus_detail_dirty);
            app.run_task(move || {
                let client = PlusClient::new();
                let req = PlusRequest::SetProcessPrivilege {
                    pid,
                    expected_create_time: expected_ct,
                    name: priv_name.clone(),
                    enabled,
                };
                let res = match client.request(&req) {
                    Ok(PlusResponse::Ok) => Ok(()),
                    Ok(PlusResponse::Error { message, .. }) => Err(message),
                    Ok(_) => Err("Unexpected response from VeltService".to_owned()),
                    Err(e) if is_service_absent_error(&e) => {
                        set_process_privilege_for_instance(pid, expected_ct, &priv_name, enabled)
                            .map_err(|err| err.to_string())
                    }
                    Err(e) => Err(format!("VeltService privilege error: {e}")),
                };
                match res {
                    Ok(()) => {
                        detail_dirty.store(true, Ordering::Release);
                        if is_en {
                            let state_lbl = if enabled { "Enabled" } else { "Disabled" };
                            format!("{state_lbl} {priv_name} on PID {pid}.")
                        } else {
                            format!(
                                "已{} PID {pid} 的 {}。",
                                if enabled { "启用" } else { "禁用" },
                                priv_name
                            )
                        }
                    }
                    Err(err) => {
                        if is_en {
                            format!("Failed to update {priv_name}: {err}")
                        } else {
                            format!("更新 {priv_name} 失败：{err}")
                        }
                    }
                }
            });
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusInstallService | UiAction::PlusUninstallService => {
            let install = matches!(action, UiAction::PlusInstallService);
            let is_en = velt_core::i18n::is_en();
            if app.ui.as_ref().is_some_and(|ui| ui.plus.service_busy) {
                return Some(DispatchFlow::Continue);
            }
            let svc_exe = match std::env::current_exe() {
                Ok(path) => path,
                Err(_) => {
                    if let Some(ui) = &mut app.ui {
                        ui.show_toast(if is_en {
                            "Failed to resolve current velt.exe path for VeltService."
                        } else {
                            "无法定位当前 velt.exe 路径，VeltService 操作已取消。"
                        });
                    }
                    return Some(DispatchFlow::Continue);
                }
            };
            if let Some(ui) = &mut app.ui {
                ui.plus.service_busy = true;
            }
            let raw_hwnd = hwnd.0 as isize;
            let svc_refresh = Arc::clone(&app.plus_service_refresh);
            let args = if install {
                "--service-install --start"
            } else {
                "--service-uninstall"
            };
            app.run_task(move || {
                // Wait for the elevated helper to actually exit on this background thread so we
                // never clear `service_busy` or race a second SCM operation while it is still running.
                let res = velt_win32::run_elevated_exe_and_wait(
                    Some(HWND(raw_hwnd as *mut _)),
                    &svc_exe,
                    args,
                    u32::MAX,
                );
                let mut pipe_verified = false;
                if matches!(res, velt_win32::ElevatedHelperResult::Exited(0)) {
                    // `StartServiceW` / `DeleteService` return once SCM accepts the transition;
                    // verify the VeltService named pipe actually transitions before reporting success.
                    if install {
                        let ro_client = PlusClient::read_only();
                        for _ in 0..20 {
                            if matches!(
                                ro_client.request(&PlusRequest::Ping),
                                Ok(PlusResponse::Pong { .. })
                            ) {
                                pipe_verified = true;
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(150));
                        }
                    } else {
                        let priv_client = PlusClient::new();
                        let ro_client = PlusClient::read_only();
                        for _ in 0..15 {
                            if priv_client.request(&PlusRequest::Ping).is_err()
                                && ro_client.request(&PlusRequest::Ping).is_err()
                            {
                                pipe_verified = true;
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(100));
                        }
                    }
                }
                svc_refresh.store(true, Ordering::Release);
                match res {
                    velt_win32::ElevatedHelperResult::Exited(0) => {
                        if install {
                            if pipe_verified {
                                if is_en {
                                    "VeltService installed and started.".to_owned()
                                } else {
                                    "VeltService 特权服务已安装并启动。".to_owned()
                                }
                            } else if is_en {
                                "VeltService registered, but its IPC pipe did not respond in time."
                                    .to_owned()
                            } else {
                                "VeltService 已注册，但 IPC 管道启动超时，请检查系统服务状态。"
                                    .to_owned()
                            }
                        } else if pipe_verified {
                            if is_en {
                                "VeltService uninstalled.".to_owned()
                            } else {
                                "VeltService 特权服务已卸载。".to_owned()
                            }
                        } else if is_en {
                            "VeltService uninstall finished, but its IPC pipe is still responding."
                                .to_owned()
                        } else {
                            "VeltService 卸载命令已执行，但服务管道尚未完全停止。".to_owned()
                        }
                    }
                    velt_win32::ElevatedHelperResult::Cancelled => {
                        if is_en {
                            "UAC authorization cancelled.".to_owned()
                        } else {
                            "已取消 UAC 管理员授权。".to_owned()
                        }
                    }
                    velt_win32::ElevatedHelperResult::TimedOut => {
                        if is_en {
                            "VeltService operation timed out.".to_owned()
                        } else {
                            "VeltService 服务操作超时。".to_owned()
                        }
                    }
                    velt_win32::ElevatedHelperResult::Exited(code) => {
                        if is_en {
                            format!("VeltService operation failed (exit code {code}).")
                        } else {
                            format!("VeltService 服务操作失败（退出码 {code}）。")
                        }
                    }
                    velt_win32::ElevatedHelperResult::WaitFailed(code) => elevated_result_read_failed(is_en, true, code),
                    velt_win32::ElevatedHelperResult::ExitCodeFailed(code) => elevated_result_read_failed(is_en, false, code),
                    velt_win32::ElevatedHelperResult::LaunchFailed(code) => {
                        if is_en {
                            format!("Failed to launch embedded VeltService helper in velt.exe (error {code}).")
                        } else {
                            format!("无法启动 velt.exe 内置服务助手（错误码 {code}）。")
                        }
                    }
                }
            });
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusInstallPawnIo => {
            let is_en = velt_core::i18n::is_en();
            if app.ui.as_ref().is_some_and(|ui| ui.plus.pawnio_busy) {
                return Some(DispatchFlow::Continue);
            }
            if let Some(ui) = &mut app.ui {
                ui.plus.pawnio_busy = true;
                ui.plus.pawnio_progress = Some(if is_en {
                    format!(
                        "Downloading PawnIO v{}...",
                        velt_core::plus::PAWNIO_RELEASE_VERSION
                    )
                } else {
                    format!(
                        "正在下载校验 PawnIO v{}…",
                        velt_core::plus::PAWNIO_RELEASE_VERSION
                    )
                });
            }
            let raw_hwnd = hwnd.0 as isize;
            let pawnio_refresh = Arc::clone(&app.plus_pawnio_refresh);
            let setup_path = velt_core::app_data_dir()
                .map(|d| {
                    d.join("downloads").join(format!(
                        "PawnIO_setup_{}.exe",
                        velt_core::plus::PAWNIO_RELEASE_VERSION
                    ))
                })
                .unwrap_or_else(|| {
                    std::env::temp_dir().join(format!(
                        "Velt_PawnIO_setup_{}.exe",
                        velt_core::plus::PAWNIO_RELEASE_VERSION
                    ))
                });
            app.run_task(move || {
                // Keep `_verified_installer` alive across elevated execution so the file stays
                // write/delete-locked (`FILE_SHARE_READ` only) from verification through launch.
                let verified_installer =
                    match velt_core::plus::download_verified_pawnio_setup(&setup_path) {
                        Ok(guard) => guard,
                        Err(err) => {
                            pawnio_refresh.store(true, Ordering::Release);
                            return match err {
                                CoreError::AccessDenied => {
                                    if is_en {
                                        "PawnIO installer signature verification failed.".to_owned()
                                    } else {
                                        "PawnIO 安装包官方数字签名校验失败，已中止安装。".to_owned()
                                    }
                                }
                                CoreError::Win32(13) => {
                                    if is_en {
                                        "PawnIO installer SHA-256 verification failed.".to_owned()
                                    } else {
                                        "PawnIO 安装包 SHA-256 哈希校验失败，请稍后重试。".to_owned()
                                    }
                                }
                                other => {
                                    if is_en {
                                        format!("Failed to download PawnIO installer: {other}")
                                    } else {
                                        format!("下载 PawnIO 官方安装包失败：{other}")
                                    }
                                }
                            };
                        }
                    };

                let res = velt_win32::run_elevated_exe_and_wait(
                    Some(HWND(raw_hwnd as *mut _)),
                    verified_installer.path(),
                    "-install -silent",
                    180_000,
                );
                drop(verified_installer);
                let mut driver_ready = false;
                if matches!(res, velt_win32::ElevatedHelperResult::Exited(0)) {
                    for _ in 0..10 {
                        let st = velt_core::plus::probe_pawnio_status();
                        if st.installed && st.driver_running {
                            driver_ready = true;
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(150));
                    }
                }
                pawnio_refresh.store(true, Ordering::Release);
                match res {
                    velt_win32::ElevatedHelperResult::Exited(0) => {
                        if driver_ready {
                            if is_en {
                                format!(
                                    "PawnIO v{} installed and verified.",
                                    velt_core::plus::PAWNIO_RELEASE_VERSION
                                )
                            } else {
                                format!(
                                    "PawnIO v{} 已自动安装并启用。",
                                    velt_core::plus::PAWNIO_RELEASE_VERSION
                                )
                            }
                        } else if is_en {
                            format!(
                                "PawnIO v{} installer finished. Refresh or restart if sensors are still initializing.",
                                velt_core::plus::PAWNIO_RELEASE_VERSION
                            )
                        } else {
                            format!(
                                "PawnIO v{} 安装程序已完成，如驱动尚未就绪请点击刷新或重启系统。",
                                velt_core::plus::PAWNIO_RELEASE_VERSION
                            )
                        }
                    }
                    velt_win32::ElevatedHelperResult::Exited(3010) => {
                        if is_en {
                            format!(
                                "PawnIO v{} installed. Restart Windows to activate the driver.",
                                velt_core::plus::PAWNIO_RELEASE_VERSION
                            )
                        } else {
                            format!(
                                "PawnIO v{} 已安装，需要重启电脑后生效。",
                                velt_core::plus::PAWNIO_RELEASE_VERSION
                            )
                        }
                    }
                    velt_win32::ElevatedHelperResult::Cancelled => {
                        if is_en {
                            "PawnIO UAC authorization cancelled.".to_owned()
                        } else {
                            "已取消 PawnIO 安装的 UAC 管理员授权。".to_owned()
                        }
                    }
                    velt_win32::ElevatedHelperResult::TimedOut => {
                        if is_en {
                            "PawnIO installation timed out.".to_owned()
                        } else {
                            "PawnIO 安装超时，请重试。".to_owned()
                        }
                    }
                    velt_win32::ElevatedHelperResult::Exited(code) => {
                        if is_en {
                            format!("PawnIO installation failed (exit code {code}).")
                        } else {
                            format!("PawnIO 安装失败（退出码 {code}）。")
                        }
                    }
                    velt_win32::ElevatedHelperResult::WaitFailed(code) => elevated_result_read_failed(is_en, true, code),
                    velt_win32::ElevatedHelperResult::ExitCodeFailed(code) => elevated_result_read_failed(is_en, false, code),
                    velt_win32::ElevatedHelperResult::LaunchFailed(code) => {
                        if is_en {
                            format!("Failed to launch PawnIO installer (error {code}).")
                        } else {
                            format!("无法启动 PawnIO 安装程序（错误码 {code}）。")
                        }
                    }
                }
            });
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusUninstallPawnIo => {
            let is_en = velt_core::i18n::is_en();
            if app.ui.as_ref().is_some_and(|ui| ui.plus.pawnio_busy) {
                return Some(DispatchFlow::Continue);
            }
            let Some(uninstaller) = velt_core::plus::pawnio_uninstaller_path() else {
                if let Some(ui) = &mut app.ui {
                    ui.show_toast(if is_en {
                        "Verified PawnIO uninstaller not found."
                    } else {
                        "未找到经签名校验的 PawnIO 卸载程序。"
                    });
                }
                return Some(DispatchFlow::Continue);
            };
            if let Some(ui) = &mut app.ui {
                ui.plus.pawnio_busy = true;
                ui.plus.pawnio_progress = Some(if is_en {
                    "Uninstalling PawnIO...".to_owned()
                } else {
                    "正在卸载 PawnIO 驱动…".to_owned()
                });
            }
            let raw_hwnd = hwnd.0 as isize;
            let pawnio_refresh = Arc::clone(&app.plus_pawnio_refresh);
            app.run_task(move || {
                let res = velt_win32::run_elevated_exe_and_wait(
                    Some(HWND(raw_hwnd as *mut _)),
                    &uninstaller,
                    "-uninstall -silent",
                    120_000,
                );
                pawnio_refresh.store(true, Ordering::Release);
                match res {
                    velt_win32::ElevatedHelperResult::Exited(0) => {
                        if is_en {
                            "PawnIO uninstalled.".to_owned()
                        } else {
                            "PawnIO 驱动已卸载。".to_owned()
                        }
                    }
                    velt_win32::ElevatedHelperResult::Exited(3010) => {
                        if is_en {
                            "PawnIO uninstalled. Restart Windows to finish cleanup.".to_owned()
                        } else {
                            "PawnIO 已卸载，重启电脑后完全生效。".to_owned()
                        }
                    }
                    velt_win32::ElevatedHelperResult::Cancelled => {
                        if is_en {
                            "PawnIO uninstall UAC cancelled.".to_owned()
                        } else {
                            "已取消 PawnIO 卸载授权。".to_owned()
                        }
                    }
                    velt_win32::ElevatedHelperResult::TimedOut => {
                        if is_en {
                            "PawnIO uninstall timed out.".to_owned()
                        } else {
                            "PawnIO 卸载超时。".to_owned()
                        }
                    }
                    velt_win32::ElevatedHelperResult::Exited(code) => {
                        if is_en {
                            format!("PawnIO uninstall failed (exit code {code}).")
                        } else {
                            format!("PawnIO 卸载失败（退出码 {code}）。")
                        }
                    }
                    velt_win32::ElevatedHelperResult::WaitFailed(code) => {
                        elevated_result_read_failed(is_en, true, code)
                    }
                    velt_win32::ElevatedHelperResult::ExitCodeFailed(code) => {
                        elevated_result_read_failed(is_en, false, code)
                    }
                    velt_win32::ElevatedHelperResult::LaunchFailed(code) => {
                        if is_en {
                            format!("Failed to launch PawnIO uninstaller (error {code}).")
                        } else {
                            format!("无法启动 PawnIO 卸载程序（错误码 {code}）。")
                        }
                    }
                }
            });
            Some(DispatchFlow::Continue)
        }
        &UiAction::PlusArmForceClose(
            pid,
            create_time,
            handle_value,
            object_address,
            object_type_index,
        ) => {
            if let Some(ui) = &mut app.ui {
                ui.plus.pending_force_close = Some(velt_ui::ForceClosePending {
                    pid,
                    create_time,
                    handle_value,
                    object_address,
                    object_type_index,
                });
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusCancelForceClose => {
            if let Some(ui) = &mut app.ui {
                ui.plus.pending_force_close = None;
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusNotifyWhenDone => {
            let name = app.state.selected_process.and_then(|(pid, ct)| {
                app.state.latest.as_ref().and_then(|s| {
                    s.processes
                        .iter()
                        .find(|p| p.pid == pid && p.create_time == ct)
                        .map(|p| p.name.clone())
                })
            });
            let _ = super::dispatch(app, hwnd, &UiAction::SelectTab(ActiveTab::Settings));
            if let Some(ui) = &mut app.ui {
                ui.settings_search.clear();
                ui.reveal_process_rules();
                ui.plus.rule_draft_kind = PlusRuleDraftKind::ProcessExit;
                if let Some(name) = name {
                    ui.plus.rule_draft_target = name;
                }
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::TogglePlusMemoryAdvanced => {
            if let Some(ui) = &mut app.ui {
                ui.plus.memory_advanced_open = !ui.plus.memory_advanced_open;
            }
            Some(DispatchFlow::Continue)
        }
        UiAction::PlusMemoryListCommand(code) => {
            let idx = match *code {
                4 => 0usize,
                5 => 1,
                3 => 2,
                130 => 3,
                _ => return Some(DispatchFlow::Continue),
            };
            let Some(cmd) = MemoryListCommand::from_u8(*code) else {
                return Some(DispatchFlow::Continue);
            };
            let Some(ui) = &mut app.ui else {
                return Some(DispatchFlow::Continue);
            };
            if ui.plus.memory_running[idx] {
                return Some(DispatchFlow::Continue);
            }
            ui.plus.memory_running[idx] = true;
            let done = Arc::clone(&app.plus_memory_done);
            let is_en = velt_core::i18n::is_en();
            let started = app.run_task(move || {
                let _guard = MemoryCommandDoneGuard {
                    done,
                    bit: 1u8 << idx,
                };
                match execute_memory_list_command(cmd) {
                    Ok(()) => {
                        if is_en {
                            "Deep memory-list command completed.".to_owned()
                        } else {
                            "深度内存清单操作已完成。".to_owned()
                        }
                    }
                    Err(e) => {
                        if is_en {
                            format!("Deep memory-list command failed: {e}")
                        } else {
                            format!("深度内存清单操作失败：{e}")
                        }
                    }
                }
            });
            if !started && let Some(ui) = &mut app.ui {
                ui.plus.memory_running[idx] = false;
            }
            Some(DispatchFlow::Continue)
        }
        _ => None,
    }
}

fn format_etw_start_error(err: &CoreError) -> String {
    let is_en = velt_core::i18n::is_en();
    match err {
        CoreError::Win32(1450) => {
            if is_en {
                "Windows ETW system logger slots are full (Error 1450). Close other kernel trace tools or retry.".to_owned()
            } else {
                "Windows 内核 ETW 会话槽位已满（Error 1450），请关闭其他内核追踪工具后重试。"
                    .to_owned()
            }
        }
        CoreError::AccessDenied => {
            if is_en {
                "Administrator or VeltService required to start kernel ETW tracing.".to_owned()
            } else {
                "启动内核 ETW 诊断需要管理员权限，建议一键安装 VeltService 特权服务。".to_owned()
            }
        }
        other => other.to_string(),
    }
}

fn plus_alerts_config_path(app: &VeltApp) -> Option<std::path::PathBuf> {
    app.data_dir.as_ref().map(|d| d.join("plus_alerts.conf"))
}

fn webhook_preset_key(p: WebhookPreset) -> &'static str {
    match p {
        WebhookPreset::GenericJson => "generic",
        WebhookPreset::Discord => "discord",
        WebhookPreset::Slack => "slack",
        WebhookPreset::Telegram => "telegram",
        WebhookPreset::Bark => "bark",
        WebhookPreset::Ntfy => "ntfy",
        WebhookPreset::Feishu => "feishu",
        WebhookPreset::WeCom => "wecom",
    }
}

fn parse_webhook_preset(s: &str) -> WebhookPreset {
    match s {
        "discord" => WebhookPreset::Discord,
        "slack" => WebhookPreset::Slack,
        "telegram" => WebhookPreset::Telegram,
        "bark" => WebhookPreset::Bark,
        "ntfy" => WebhookPreset::Ntfy,
        "feishu" => WebhookPreset::Feishu,
        "wecom" => WebhookPreset::WeCom,
        _ => WebhookPreset::GenericJson,
    }
}

fn post_action_key(a: PostAlertAction) -> &'static str {
    match a {
        PostAlertAction::None => "none",
        PostAlertAction::LockWorkstation => "lock",
        PostAlertAction::Sleep => "sleep",
        PostAlertAction::Hibernate => "hibernate",
        PostAlertAction::Shutdown => "shutdown",
    }
}

fn parse_post_action(s: &str) -> PostAlertAction {
    match s {
        "lock" => PostAlertAction::LockWorkstation,
        "sleep" => PostAlertAction::Sleep,
        "hibernate" => PostAlertAction::Hibernate,
        "shutdown" => PostAlertAction::Shutdown,
        _ => PostAlertAction::None,
    }
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

fn encode_alert_rule_line(rule: &AlertRule) -> String {
    let enabled = if rule.enabled { 1 } else { 0 };
    let pa = post_action_key(rule.post_action);
    let mut out = String::new();
    match &rule.kind {
        AlertRuleKind::LowLoadSustained {
            max_cpu_percent,
            max_gpu_percent,
            sustained_secs,
        } => {
            let gpu_str = max_gpu_percent.map_or(-1i32, i32::from);
            let _ = std::fmt::Write::write_fmt(
                &mut out,
                format_args!(
                    "rule={}|{enabled}|low_load|{max_cpu_percent}|{gpu_str}|{sustained_secs}|{pa}\n",
                    rule.id
                ),
            );
        }
        AlertRuleKind::HighTemperatureSustained {
            min_temp_celsius,
            sustained_secs,
        } => {
            let _ = std::fmt::Write::write_fmt(
                &mut out,
                format_args!(
                    "rule={}|{enabled}|high_temp|{min_temp_celsius}|0|{sustained_secs}|{pa}\n",
                    rule.id
                ),
            );
        }
        AlertRuleKind::HighMemorySustained {
            min_memory_percent,
            sustained_secs,
        } => {
            let _ = std::fmt::Write::write_fmt(
                &mut out,
                format_args!(
                    "rule={}|{enabled}|high_mem|{min_memory_percent}|0|{sustained_secs}|{pa}\n",
                    rule.id
                ),
            );
        }
        AlertRuleKind::ProcessExit {
            pid,
            expected_create_time,
            process_name,
        } => {
            let create_time = expected_create_time.unwrap_or(0);
            let _ = std::fmt::Write::write_fmt(
                &mut out,
                format_args!(
                    "rule={}|{enabled}|process_exit|{pid}|{create_time}|0|{pa}|{process_name}\n",
                    rule.id
                ),
            );
        }
    }
    out
}

fn parse_alert_rule_line(v: &str, away_threshold_secs: u64) -> Option<AlertRule> {
    // Keep the process name intact even if it contains `|` by limiting to
    // the seven separators before it.
    let parts: Vec<&str> = v.splitn(8, '|').collect();
    if parts.len() < 7 {
        return None;
    }
    let id = parts[0].parse::<u64>().ok().filter(|&id| id != 0)?;
    let enabled = parts[1] == "1";
    let post_action = parse_post_action(parts[6]);
    let kind = match parts[2] {
        "process_exit" => {
            if parts.len() < 8 {
                return None;
            }
            let pid = parts[3].parse::<u32>().ok().filter(|&pid| pid != 0)?;
            let create_time = parts[4].parse::<u64>().ok()?;
            let name = parts[7].trim();
            if name.is_empty() {
                return None;
            }
            AlertRuleKind::ProcessExit {
                pid,
                expected_create_time: (create_time > 0).then_some(create_time),
                process_name: name.to_owned(),
            }
        }
        "low_load" => {
            let cpu = parts[3].parse::<u8>().ok()?;
            let gpu = parts[4]
                .parse::<i32>()
                .ok()
                .filter(|&g| (0..=100).contains(&g))
                .map(|g| g as u8);
            let secs = parts[5].parse::<u32>().ok()?;
            AlertRuleKind::LowLoadSustained {
                max_cpu_percent: cpu.clamp(1, 100),
                max_gpu_percent: gpu,
                sustained_secs: secs.clamp(5, 86_400),
            }
        }
        "high_temp" => {
            let temp = parts[3].parse::<i32>().ok()?;
            let secs = parts[5].parse::<u32>().ok()?;
            AlertRuleKind::HighTemperatureSustained {
                min_temp_celsius: temp.clamp(30, 125),
                sustained_secs: secs.clamp(5, 86_400),
            }
        }
        "high_mem" => {
            let mem = parts[3].parse::<u8>().ok()?;
            let secs = parts[5].parse::<u32>().ok()?;
            AlertRuleKind::HighMemorySustained {
                min_memory_percent: mem.clamp(10, 100),
                sustained_secs: secs.clamp(5, 86_400),
            }
        }
        _ => return None,
    };
    let is_one_shot = matches!(
        kind,
        AlertRuleKind::LowLoadSustained { .. } | AlertRuleKind::ProcessExit { .. }
    );
    Some(AlertRule {
        id,
        name: format!("Rule #{id}"),
        enabled,
        kind,
        severity: if post_action == PostAlertAction::Shutdown {
            AlertSeverity::Critical
        } else {
            AlertSeverity::Warning
        },
        only_when_away: true,
        away_threshold_secs: away_threshold_secs.min(u32::MAX as u64) as u32,
        cooldown_secs: 300,
        one_shot: is_one_shot,
        post_action,
    })
}

pub(crate) fn save_plus_alerts_config(app: &mut VeltApp) {
    let Some(path) = plus_alerts_config_path(app) else {
        return;
    };
    let Some(ui) = &mut app.ui else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut out = String::with_capacity(512);
    let _ = std::fmt::Write::write_fmt(
        &mut out,
        format_args!(
            "away_enabled={}\naway_threshold_secs={}\nwebhook_preset={}\n",
            if ui.plus.away_enabled { 1 } else { 0 },
            ui.plus.away_threshold_secs,
            webhook_preset_key(ui.plus.webhook_preset),
        ),
    );

    let trimmed_url = ui.plus.webhook_url.trim();
    let mut dpapi_ok = false;
    if !trimmed_url.is_empty()
        && let Ok(blob) = velt_core::plus::dpapi_protect(trimmed_url.as_bytes())
    {
        let _ = std::fmt::Write::write_fmt(
            &mut out,
            format_args!("webhook_dpapi={}\n", encode_hex(&blob)),
        );
        dpapi_ok = true;
    }

    for rule in app.plus_alert_engine.rules() {
        out.push_str(&encode_alert_rule_line(rule));
    }

    let wrote = velt_core::atomic_write_file(&path, out.as_bytes()).is_ok();
    ui.plus.webhook_url_saved = wrote && dpapi_ok;
}

pub(crate) fn load_plus_alerts_config(app: &mut VeltApp) {
    let Some(path) = plus_alerts_config_path(app) else {
        return;
    };
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return;
    };
    let mut away_enabled = false;
    let mut away_threshold_secs = 300u64;
    let mut webhook_preset = WebhookPreset::Discord;
    let mut webhook_url = String::new();
    let mut webhook_url_saved = false;
    let mut max_id = 0u64;

    for line in raw.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k {
            "away_enabled" => away_enabled = v == "1",
            "away_threshold_secs" => {
                if let Ok(secs) = v.parse::<u64>() {
                    away_threshold_secs = secs.clamp(30, 86_400);
                }
            }
            "webhook_preset" => webhook_preset = parse_webhook_preset(v),
            "webhook_dpapi" => {
                if let Some(blob) = decode_hex(v)
                    && let Ok(plain) = velt_core::plus::dpapi_unprotect(&blob)
                    && let Ok(url) = String::from_utf8(plain)
                    && !url.trim().is_empty()
                {
                    webhook_url = url;
                    webhook_url_saved = true;
                }
            }
            "rule" => {
                if let Some(rule) = parse_alert_rule_line(v, away_threshold_secs) {
                    let id = rule.id;
                    app.plus_alert_engine.upsert_rule(rule);
                    max_id = max_id.max(id);
                }
            }
            _ => {}
        }
    }

    app.plus_next_rule_id = app.plus_next_rule_id.max(max_id);
    if let Some(ui) = &mut app.ui {
        ui.plus.away_enabled = away_enabled;
        ui.plus.away_threshold_secs = away_threshold_secs;
        ui.plus.webhook_preset = webhook_preset;
        ui.plus.webhook_url = webhook_url;
        ui.plus.webhook_url_saved = webhook_url_saved;
        ui.plus.alert_rules = app.plus_alert_engine.rules().to_vec();
    }
}

fn elevated_result_read_failed(is_en: bool, waiting: bool, code: u32) -> String {
    match (is_en, waiting) {
        (true, true) => format!("Could not wait for the elevated helper (Win32 {code})."),
        (true, false) => format!("Could not read the elevated helper exit code (Win32 {code})."),
        (false, true) => format!("等待提权助手失败（Win32 {code}）。"),
        (false, false) => format!("无法读取提权助手退出码（Win32 {code}）。"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alert_settings_use_only_the_instance_directory() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("velt-alerts-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let mut app = VeltApp::new_with_environment(None, None, None, Some(&dir), false);
        let mut ui = velt_ui::VeltUi::new(96)?;
        ui.plus.away_threshold_secs = 123;
        app.ui = Some(ui);
        save_plus_alerts_config(&mut app);
        let path = dir.join("plus_alerts.conf");
        assert!(path.is_file());
        app.ui.as_mut().unwrap().plus.away_threshold_secs = 456;
        app.data_dir = None;
        load_plus_alerts_config(&mut app);
        assert_eq!(app.ui.as_ref().unwrap().plus.away_threshold_secs, 456);
        save_plus_alerts_config(&mut app);
        app.data_dir = Some(dir.clone());
        load_plus_alerts_config(&mut app);
        assert_eq!(app.ui.as_ref().unwrap().plus.away_threshold_secs, 123);
        std::fs::remove_file(path)?;
        std::fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn alert_rule_config_round_trips_process_exit_and_all_post_actions() {
        let rules = [
            AlertRule {
                id: 7,
                name: "Rule #7".to_owned(),
                enabled: true,
                kind: AlertRuleKind::ProcessExit {
                    pid: 4242,
                    expected_create_time: Some(987_654_321),
                    process_name: "worker|odd name.exe".to_owned(),
                },
                severity: AlertSeverity::Warning,
                only_when_away: true,
                away_threshold_secs: 300,
                cooldown_secs: 300,
                one_shot: true,
                post_action: PostAlertAction::Hibernate,
            },
            AlertRule {
                id: 8,
                name: "Rule #8".to_owned(),
                enabled: false,
                kind: AlertRuleKind::LowLoadSustained {
                    max_cpu_percent: 5,
                    max_gpu_percent: Some(10),
                    sustained_secs: 60,
                },
                severity: AlertSeverity::Critical,
                only_when_away: true,
                away_threshold_secs: 300,
                cooldown_secs: 300,
                one_shot: true,
                post_action: PostAlertAction::Shutdown,
            },
            AlertRule {
                id: 9,
                name: "Rule #9".to_owned(),
                enabled: true,
                kind: AlertRuleKind::HighTemperatureSustained {
                    min_temp_celsius: 85,
                    sustained_secs: 15,
                },
                severity: AlertSeverity::Warning,
                only_when_away: true,
                away_threshold_secs: 300,
                cooldown_secs: 300,
                one_shot: false,
                post_action: PostAlertAction::Sleep,
            },
            AlertRule {
                id: 10,
                name: "Rule #10".to_owned(),
                enabled: true,
                kind: AlertRuleKind::HighMemorySustained {
                    min_memory_percent: 90,
                    sustained_secs: 15,
                },
                severity: AlertSeverity::Warning,
                only_when_away: true,
                away_threshold_secs: 300,
                cooldown_secs: 300,
                one_shot: false,
                post_action: PostAlertAction::LockWorkstation,
            },
        ];
        for rule in rules {
            let line = encode_alert_rule_line(&rule);
            let payload = line
                .trim_end()
                .strip_prefix("rule=")
                .unwrap_or_else(|| panic!("missing rule prefix: {line:?}"));
            let parsed = parse_alert_rule_line(payload, 300)
                .unwrap_or_else(|| panic!("failed to parse {line:?}"));
            assert_eq!(parsed.id, rule.id);
            assert_eq!(parsed.enabled, rule.enabled);
            assert_eq!(parsed.kind, rule.kind);
            assert_eq!(parsed.one_shot, rule.one_shot);
            assert_eq!(parsed.post_action, rule.post_action);
            assert_eq!(parsed.severity, rule.severity);
        }
    }
}
