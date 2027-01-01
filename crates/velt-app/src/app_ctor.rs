//! Constructors and environment initialization for `VeltApp`.

use super::*;

impl VeltApp {
    pub(crate) fn new(
        takeover_pid: Option<u32>,
        initial_tab: Option<u8>,
        instance_guard: Option<SingleInstanceGuard>,
    ) -> Self {
        Self::new_with_data_dir(
            takeover_pid,
            initial_tab,
            instance_guard,
            velt_core::app_data_dir().as_deref(),
        )
    }

    pub(crate) fn new_with_data_dir(
        takeover_pid: Option<u32>,
        initial_tab: Option<u8>,
        instance_guard: Option<SingleInstanceGuard>,
        data_dir: Option<&std::path::Path>,
    ) -> Self {
        Self::new_with_environment(
            takeover_pid,
            initial_tab,
            instance_guard,
            data_dir,
            query_system_taskbar_dark_mode().unwrap_or(true),
        )
    }

    pub(crate) fn new_with_environment(
        takeover_pid: Option<u32>,
        initial_tab: Option<u8>,
        instance_guard: Option<SingleInstanceGuard>,
        data_dir: Option<&std::path::Path>,
        taskbar_dark: bool,
    ) -> Self {
        let (maintenance_output, maintenance_ready) = mpsc::channel();
        let (update_tx, update_rx) = mpsc::channel();
        let pending_clean = Arc::new(Mutex::new(Vec::new()));
        let clean_in_flight = Arc::new(AtomicBool::new(false));
        Self {
            #[cfg(test)]
            input_probe: None,
            state: AppState::new(),
            shared: SharedSnapshot::new(),
            tab_worker: None,
            detail_worker: None,
            handles_worker: None,
            trust_worker: None,
            copy_path_worker: None,
            detail_request: None,
            detail_in_flight: false,
            detail_retry: ReadRetry::default(),
            handles_in_flight: None,
            handles_retry: ReadRetry::default(),
            maintenance: None,
            unsaved_rules: None,
            maintenance_ready,
            maintenance_thread: None,
            maintenance_output: Some(maintenance_output),
            rules: Arc::from([]),
            wait_worker: None,
            smart_worker: None,
            #[cfg(feature = "plus")]
            plus_etw_worker: None,
            #[cfg(feature = "plus")]
            plus_etw_backend: None,
            #[cfg(feature = "plus")]
            plus_audit_worker: None,
            #[cfg(feature = "plus")]
            plus_driver_digest_worker: None,
            #[cfg(feature = "plus")]
            plus_driver_digest_pending: None,
            #[cfg(feature = "plus")]
            plus_sensor_worker: None,
            #[cfg(feature = "plus")]
            plus_service_update_worker: None,
            #[cfg(feature = "plus")]
            plus_delivery_queue: None,
            #[cfg(feature = "plus")]
            plus_pending_deliveries: std::collections::VecDeque::new(),
            #[cfg(feature = "plus")]
            plus_next_delivery_id: 0,
            #[cfg(feature = "plus")]
            plus_pending_test_job_id: None,
            #[cfg(feature = "plus")]
            plus_alert_engine: velt_core::plus::AlertEngine::default(),
            #[cfg(feature = "plus")]
            plus_next_rule_id: 0,
            #[cfg(feature = "plus")]
            plus_start_instant: std::time::Instant::now(),
            #[cfg(feature = "plus")]
            plus_detail_dirty: Arc::new(AtomicBool::new(false)),
            #[cfg(feature = "plus")]
            plus_service_accelerated: Arc::new(std::sync::atomic::AtomicU8::new(0)),
            #[cfg(feature = "plus")]
            plus_service_refresh: Arc::new(AtomicBool::new(false)),
            #[cfg(feature = "plus")]
            plus_pawnio_refresh: Arc::new(AtomicBool::new(false)),
            #[cfg(feature = "plus")]
            plus_memory_done: Arc::new(std::sync::atomic::AtomicU8::new(0)),
            #[cfg(feature = "plus")]
            plus_last_sensor_refresh: None,
            #[cfg(feature = "plus")]
            plus_last_pool_refresh: None,
            #[cfg(feature = "plus")]
            protection_worker: None,
            #[cfg(feature = "plus")]
            plus_last_protection_scan: None,
            smart_request_seq: 0,
            smart_request_page_gen: 0,
            pending_toast: Arc::default(),
            pending_clipboard: Arc::default(),
            pending_clean: pending_clean.clone(),
            clean_in_flight: clean_in_flight.clone(),
            launched_command: Arc::new(Mutex::new(None)),
            pending_services: Arc::new(Mutex::new(None)),
            tab_poll_due: None,
            locker_worker: None,
            icon_tx: None,
            icon_ready: Arc::new(Mutex::new(Vec::new())),
            icon_queued: HashSet::new(),
            pill_shared: Rc::new(RefCell::new({
                let outcome = data_dir
                    .map(|dir| velt_core::load_settings_checked_from(&dir.join("settings.json")))
                    .unwrap_or_else(|| {
                        velt_core::SettingsLoadOutcome::Missing(VeltSettings::default())
                    });
                let settings_load_failed = outcome.is_error();
                let settings = outcome.into_settings();
                PillShared {
                    maintenance: None,
                    data_dir: data_dir.map(std::path::Path::to_owned),
                    settings_load_failed,
                    settings_dirty: false,
                    settings_save_failed: false,
                    settings_unwritten: false,
                    settings_revision: 0,
                    settings,
                    theme: Theme::light(),
                    pill_transition: None,
                    taskbar_transition: None,
                    taskbar_frame: None,
                    pill_placement: None,
                    pill_frame_at: None,
                    widget_motion_enabled: true,
                    cpu_pct: None,
                    mem_pct: 0.0,
                    mem_used_bytes: 0,
                    rx_bps: None,
                    tx_bps: None,
                    gpu_pct: None,
                    npu_pct: None,
                    disk_pct: None,
                    temp_celsius: None,
                    #[cfg(feature = "plus")]
                    power_watts: None,
                    #[cfg(feature = "plus")]
                    fan_rpm: None,
                    #[cfg(feature = "plus")]
                    fan_percent: None,
                    cpu_spark: [0.0; 16],
                    pill_hwnd: None,
                    taskbar_hwnd: None,
                    taskbar_topmost_guard: TaskbarTopmostGuard::default(),
                    taskbar_vertical: false,
                    taskbar_dark,
                    main_hwnd: None,
                    pending_clean,
                    clean_in_flight,
                }
            })),
            last_auto_clean: None,
            automatic_clean_retry: None,
            last_watch_save: None,
            watch_writer: None,
            last_interval_clean: None,
            fullscreen_throttled: false,
            collector: None,
            collector_started: std::time::Instant::now(),
            last_sample_success: None,
            ui: None,
            hwnd: None,
            dpi: 96,
            animating: false,
            caret_timer_on: false,
            deferred_start: InitStage::Pending,
            start_minimized: false,
            pressed_action: None,
            window_spy_active: false,
            pending_window_pick: None,
            registered_hotkeys: [None; 4],
            takeover_pid,
            data_dir: data_dir.map(std::path::Path::to_owned),
            initial_tab,
            instance_guard,
            update_tx,
            update_rx,
            update_in_flight: false,
            update_generation: 0,
            pending_update_popup_tag: None,
            shown_update_popup_tag: None,
            proc_type_buf: String::new(),
            proc_type_at: None,
        }
    }
}
