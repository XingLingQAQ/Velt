//! Extensible zero-heap-allocation internationalization (i18n) system.
//!
//! Adding a new language:
//! 1. Add a locale module (e.g. `ja_jp.rs`) defining `pub static JA_JP: Strings = Strings { ... };`.
//! 2. Add a variant to [`Language`] and [`ResolvedLang`] plus its [`LanguageMeta`] entry in
//!    [`SUPPORTED_LANGUAGES`].
//! 3. Wire the new variant in [`strings_for`], [`Language::as_str`], [`Language::parse`], and
//!    [`resolve_lang_id`]. The compiler guarantees zero missing translations.

mod en_us;
mod zh_cn;

use std::sync::atomic::{AtomicU8, Ordering};

use windows::Win32::Globalization::GetUserDefaultUILanguage;

pub use en_us::EN_US;
pub use zh_cn::ZH_CN;

/// User-selectable language preference stored in settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    #[default]
    Auto,
    ZhCn,
    EnUs,
}

impl Language {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().trim_matches('"').to_ascii_lowercase().as_str() {
            "zh-cn" | "zh_cn" | "zh" | "zh-hans" => Self::ZhCn,
            "en-us" | "en_us" | "en" => Self::EnUs,
            _ => Self::Auto,
        }
    }

    pub fn resolve(self) -> ResolvedLang {
        match self {
            Self::Auto => detect_system_language(),
            Self::ZhCn => ResolvedLang::ZhCn,
            Self::EnUs => ResolvedLang::EnUs,
        }
    }
}

/// Concrete active UI language resolved from [`Language`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ResolvedLang {
    ZhCn = 0,
    EnUs = 1,
}

impl ResolvedLang {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::EnUs,
            _ => Self::ZhCn,
        }
    }

    pub const fn code(self) -> &'static str {
        self.meta().code
    }

    pub const fn dwrite_locale(self) -> &'static str {
        self.meta().dwrite_locale
    }

    pub const fn ui_font(self) -> &'static str {
        self.meta().ui_font
    }

    pub const fn meta(self) -> &'static LanguageMeta {
        match self {
            Self::ZhCn => &SUPPORTED_LANGUAGES[0],
            Self::EnUs => &SUPPORTED_LANGUAGES[1],
        }
    }
}

/// Static metadata describing a supported concrete language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanguageMeta {
    pub lang: Language,
    pub code: &'static str,
    pub native_name: &'static str,
    pub dwrite_locale: &'static str,
    pub ui_font: &'static str,
}

/// All supported concrete languages in display order for Settings and Onboarding UI.
pub const SUPPORTED_LANGUAGES: &[LanguageMeta] = &[
    LanguageMeta {
        lang: Language::ZhCn,
        code: "zh-CN",
        native_name: "简体中文",
        dwrite_locale: "zh-CN",
        ui_font: "Microsoft YaHei UI",
    },
    LanguageMeta {
        lang: Language::EnUs,
        code: "en-US",
        native_name: "English",
        dwrite_locale: "en-US",
        ui_font: "Segoe UI",
    },
];

/// Primary LANGID for Chinese (`LANG_CHINESE`).
const PRIMARY_LANG_CHINESE: u16 = 0x04;

/// Pure mapping from a Windows `LANGID` to a [`ResolvedLang`].
pub const fn resolve_lang_id(lang_id: u16) -> ResolvedLang {
    if (lang_id & 0x03FF) == PRIMARY_LANG_CHINESE {
        ResolvedLang::ZhCn
    } else {
        ResolvedLang::EnUs
    }
}

/// Detects the current Windows user UI language.
pub fn detect_system_language() -> ResolvedLang {
    // SAFETY: GetUserDefaultUILanguage takes no pointers and returns the current user UI LANGID.
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    resolve_lang_id(lang_id)
}

static CURRENT_LANG: AtomicU8 = AtomicU8::new(ResolvedLang::ZhCn as u8);

/// Sets the active global UI language in O(1) without locking or heap allocation.
#[inline]
pub fn set_current_lang(lang: ResolvedLang) {
    CURRENT_LANG.store(lang.as_u8(), Ordering::Relaxed);
}

/// Returns the active global UI language in O(1) without locking or heap allocation.
#[inline]
pub fn current_lang() -> ResolvedLang {
    ResolvedLang::from_u8(CURRENT_LANG.load(Ordering::Relaxed))
}

/// Resolves and applies a [`Language`] setting, returning the active [`ResolvedLang`].
pub fn apply_language_setting(setting: Language) -> ResolvedLang {
    let resolved = setting.resolve();
    set_current_lang(resolved);
    resolved
}

/// Returns the static string table for a specific [`ResolvedLang`] in O(1) with zero allocation.
#[inline]
pub const fn strings_for(lang: ResolvedLang) -> &'static Strings {
    match lang {
        ResolvedLang::ZhCn => &ZH_CN,
        ResolvedLang::EnUs => &EN_US,
    }
}

/// Returns the active static string table in O(1) with zero heap allocation.
#[inline]
pub fn strings() -> &'static Strings {
    strings_for(current_lang())
}

/// Formats a localized template containing a single `{}` placeholder.
pub fn fmt1(template: &str, arg: &dyn std::fmt::Display) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(template.len() + 16);
    if let Some((before, after)) = template.split_once("{}") {
        out.push_str(before);
        let _ = write!(out, "{arg}");
        out.push_str(after);
    } else {
        out.push_str(template);
    }
    out
}

/// Checks whether an integrity label represents an elevated (High or System) process
/// across all supported locales so mid-session language switches remain accurate.
#[inline]
pub fn is_elevated_integrity(label: &str) -> bool {
    label == ZH_CN.core.integrity_high
        || label == ZH_CN.core.integrity_system
        || label == EN_US.core.integrity_high
        || label == EN_US.core.integrity_system
}

macro_rules! string_group {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            $(pub $field:ident: &'static str,)*
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy)]
        pub struct $name {
            $(pub $field: &'static str,)*
        }

        #[cfg(test)]
        impl $name {
            pub(crate) fn assert_non_empty(&self, group: &str) {
                $(
                    assert!(
                        !self.$field.trim().is_empty(),
                        "empty i18n string: {group}.{}",
                        stringify!($field)
                    );
                )*
            }

            pub(crate) fn assert_no_cjk(&self, group: &str) {
                $(
                    assert!(
                        !self.$field.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)),
                        "unexpected CJK in English i18n string: {group}.{} = {:?}",
                        stringify!($field),
                        self.$field
                    );
                )*
            }
        }
    };
}

/// Complete localized string table organized by crate/domain.
///
/// Wave 2/3 can extend this struct with `ui` and `onboarding` sub-structs.
#[derive(Debug, Clone, Copy)]
pub struct Strings {
    pub common: CommonStrings,
    pub core: CoreStrings,
    pub state: StateStrings,
    pub win32: Win32Strings,
    pub tray: TrayStrings,
    pub app: AppStrings,
    pub errors: ErrorStrings,
    pub ui_settings: UiSettingsStrings,
}

#[cfg(test)]
impl Strings {
    pub(crate) fn assert_all_non_empty(&self) {
        self.common.assert_non_empty("common");
        self.core.assert_non_empty("core");
        self.state.assert_non_empty("state");
        self.win32.assert_non_empty("win32");
        self.tray.assert_non_empty("tray");
        self.app.assert_non_empty("app");
        self.errors.assert_non_empty("errors");
        self.ui_settings.assert_non_empty("ui_settings");
    }

    pub(crate) fn assert_all_no_cjk(&self) {
        self.common.assert_no_cjk("common");
        self.core.assert_no_cjk("core");
        self.state.assert_no_cjk("state");
        self.win32.assert_no_cjk("win32");
        self.tray.assert_no_cjk("tray");
        self.app.assert_no_cjk("app");
        self.errors.assert_no_cjk("errors");
        self.ui_settings.assert_no_cjk("ui_settings");
    }
}

string_group! {
    /// Shared labels reused across crates.
    pub struct CommonStrings {
        pub unknown: &'static str,
        pub other: &'static str,
        pub running: &'static str,
        pub enabled: &'static str,
        pub disabled: &'static str,
        pub copy_failed: &'static str,
        pub copy_name_fmt: &'static str,
        pub located_in_explorer: &'static str,
    }
}

string_group! {
    /// Runtime strings for `velt-core`.
    pub struct CoreStrings {
        // autostart_task.rs
        pub autostart_stage_validate_path: &'static str,
        pub autostart_stage_read_user: &'static str,
        pub autostart_stage_connect_service: &'static str,
        pub autostart_stage_read_task: &'static str,
        pub autostart_stage_resolve_account: &'static str,
        pub autostart_stage_read_config: &'static str,
        pub autostart_stage_save_config: &'static str,
        pub autostart_stage_repair_security: &'static str,
        pub autostart_stage_remove_task: &'static str,
        pub autostart_error_suffix: &'static str,

        // file_ops.rs
        pub file_ops_reparse_unsupported: &'static str,
        pub file_ops_missing_target_dir: &'static str,

        // history.rs
        pub history_invalid_header: &'static str,
        pub history_unsupported_version: &'static str,
        pub history_exceeds_capacity: &'static str,
        pub history_incomplete_read: &'static str,
        pub history_truncated: &'static str,
        pub history_invalid_net_flag: &'static str,
        pub history_invalid_name_len: &'static str,
        pub history_invalid_name_utf8: &'static str,
        pub history_path_unavailable: &'static str,
        pub history_open_failed: &'static str,
        pub history_meta_failed: &'static str,
        pub history_invalid_file_type_or_size: &'static str,

        // lib.rs (ProcessCategory, integrity, net adapters)
        pub cat_app: &'static str,
        pub cat_background: &'static str,
        pub cat_windows: &'static str,
        pub integrity_system: &'static str,
        pub integrity_high: &'static str,
        pub integrity_medium: &'static str,
        pub integrity_low: &'static str,
        pub net_adapter_disconnected: &'static str,
        pub net_all_adapters_prefix: &'static str,
        pub net_all_adapters_suffix: &'static str,

        // lock.rs
        pub lock_type_window_app: &'static str,
        pub lock_type_background_window: &'static str,
        pub lock_type_windows_service: &'static str,
        pub lock_type_critical_process: &'static str,
        pub lock_type_process_image: &'static str,
        pub lock_type_working_dir: &'static str,
        pub lock_err_access_denied: &'static str,
        pub lock_err_invalid_path: &'static str,
        pub lock_err_not_found: &'static str,
        pub lock_err_generic_prefix: &'static str,

        // memory.rs
        pub trigger_manual: &'static str,
        pub trigger_tray: &'static str,
        pub trigger_threshold: &'static str,
        pub trigger_scheduled: &'static str,
        pub trigger_hotkey: &'static str,
        pub trigger_pill: &'static str,
        pub trigger_taskbar: &'static str,
        pub mem_clean_admin_required: &'static str,
        pub mem_clean_freed_prefix: &'static str,
        pub mem_clean_freed_open_paren: &'static str,
        pub mem_clean_freed_arrow: &'static str,
        pub mem_clean_freed_close_paren: &'static str,
        pub mem_clean_done_prefix: &'static str,
        pub mem_clean_done_mid: &'static str,
        pub mem_clean_done_suffix: &'static str,
        pub mem_mode_gentle: &'static str,
        pub mem_mode_deep: &'static str,

        // peb.rs
        pub peb_wow64_unsupported: &'static str,

        // process.rs
        pub io_prio_very_low: &'static str,
        pub io_prio_low: &'static str,
        pub io_prio_normal: &'static str,
        pub io_prio_high: &'static str,
        pub role_gpu_process: &'static str,
        pub role_renderer: &'static str,
        pub role_network_service: &'static str,
        pub role_audio_service: &'static str,
        pub role_storage_service: &'static str,
        pub role_utility: &'static str,
        pub role_crashpad: &'static str,
        pub role_plugin: &'static str,
        pub role_extension: &'static str,
        pub role_zygote: &'static str,
        pub role_broker: &'static str,
        pub extra_windows_prefix: &'static str,
        pub extra_windows_suffix: &'static str,

        // rules.rs
        pub rule_priority_idle: &'static str,
        pub rule_priority_below_normal: &'static str,
        pub rule_priority_normal: &'static str,
        pub rule_priority_above_normal: &'static str,
        pub rule_priority_high: &'static str,
        pub rule_priority_realtime: &'static str,
        pub rule_eco_on: &'static str,
        pub rule_eco_off: &'static str,
        pub rule_mem_alert_prefix: &'static str,
        pub rule_mem_alert_suffix: &'static str,

        // semantic.rs
        pub sem_renderer: &'static str,
        pub sem_network: &'static str,
        pub sem_audio: &'static str,
        pub sem_storage: &'static str,
        pub sem_utility: &'static str,
        pub sem_plugin: &'static str,
        pub sem_crashpad: &'static str,
        pub sem_extension: &'static str,

        // smart.rs
        pub smart_healthy: &'static str,
        pub smart_warning: &'static str,
        pub smart_critical: &'static str,
        pub smart_protected_skipped: &'static str,
        pub smart_sleeping: &'static str,
        pub smart_access_denied: &'static str,
        pub smart_unavailable: &'static str,
        pub smart_physical_drive_prefix: &'static str,
        pub smart_admin_for_health: &'static str,
        pub smart_open_device_failed: &'static str,
        pub smart_power_state_unknown: &'static str,
        pub smart_sleeping_detail: &'static str,
        pub smart_controller_unknown: &'static str,
        pub smart_protected_device_detail: &'static str,
        pub smart_raid_controller_detail: &'static str,
        pub smart_admin_for_smart: &'static str,
        pub smart_rw_unsupported: &'static str,
        pub smart_active_state_unknown: &'static str,
        pub smart_admin_for_nvme: &'static str,
        pub smart_basic_health_temp_only: &'static str,
        pub smart_bridge_no_smart: &'static str,

        // trust.rs
        pub trust_unusual_system_name: &'static str,

        // updater.rs
        pub updater_win32_error_prefix: &'static str,
        pub updater_github_http_prefix: &'static str,
        pub updater_check_http_prefix: &'static str,
        pub updater_check_http_suffix: &'static str,
        pub updater_no_version_parsed: &'static str,
        pub updater_untrusted_publisher: &'static str,
        pub updater_download_http_prefix: &'static str,
        pub updater_download_http_suffix: &'static str,
        pub updater_invalid_pe: &'static str,
        pub updater_new_version_not_ready_prefix: &'static str,
        pub updater_dir_unknown: &'static str,
        pub updater_launch_failed_restored: &'static str,

        // wait_chain.rs
        pub wait_deadlock_prefix: &'static str,
        pub wait_deadlock_nodes_mid: &'static str,
        pub wait_deadlock_queried_mid: &'static str,
        pub wait_deadlock_failed_mid: &'static str,
        pub wait_deadlock_skipped_suffix: &'static str,
        pub wait_indeterminate_prefix: &'static str,
        pub wait_indeterminate_failed_mid: &'static str,
        pub wait_indeterminate_skipped_suffix: &'static str,
        pub wait_partial_prefix: &'static str,
        pub wait_partial_queried_mid: &'static str,
        pub wait_partial_failed_mid: &'static str,
        pub wait_partial_skipped_suffix: &'static str,
        pub wait_clean_prefix: &'static str,
        pub wait_clean_queried_mid: &'static str,
        pub wait_clean_nodes_suffix: &'static str,
    }
}

string_group! {
    /// Runtime strings for `velt-state`.
    pub struct StateStrings {
        // anomaly.rs
        pub anomaly_memory: &'static str,
        pub anomaly_handles: &'static str,
        pub anomaly_child_processes: &'static str,
        pub anomaly_cpu: &'static str,
        pub anomaly_hung: &'static str,
        pub anomaly_rule_memory: &'static str,
        pub anomaly_criteria_memory: &'static str,
        pub anomaly_criteria_handles: &'static str,
        pub anomaly_criteria_child_processes: &'static str,
        pub anomaly_criteria_cpu: &'static str,
        pub anomaly_criteria_hung: &'static str,
        pub anomaly_criteria_rule_memory: &'static str,
        pub anomaly_state_warming_up: &'static str,
        pub anomaly_state_normal: &'static str,
        pub anomaly_state_pending: &'static str,
        pub anomaly_state_active: &'static str,
        pub anomaly_state_recovering: &'static str,

        // lib.rs
        pub power_very_high: &'static str,
        pub power_high: &'static str,
        pub power_medium: &'static str,
        pub power_low: &'static str,
        pub power_very_low: &'static str,
        pub status_hung: &'static str,
        pub status_suspended: &'static str,
        pub status_efficiency_mode: &'static str,
        pub filter_all_protocols: &'static str,
        pub filter_all_states: &'static str,

        // csv.rs
        pub svc_status_stopped: &'static str,
        pub svc_status_paused: &'static str,
        pub svc_status_start_pending: &'static str,
        pub svc_status_stop_pending: &'static str,
        pub svc_start_auto: &'static str,
        pub svc_start_auto_delayed: &'static str,
        pub svc_start_manual: &'static str,
        pub svc_start_boot: &'static str,
        pub svc_start_system: &'static str,
        pub startup_folder: &'static str,
        pub csv_col_name: &'static str,
        pub csv_col_status: &'static str,
        pub csv_col_memory: &'static str,
        pub csv_col_disk: &'static str,
        pub csv_col_network: &'static str,
        pub csv_col_threads: &'static str,
        pub csv_col_handles: &'static str,
        pub csv_col_service_name: &'static str,
        pub csv_col_display_name: &'static str,
        pub csv_col_start_type: &'static str,
        pub csv_col_description: &'static str,
        pub csv_col_source: &'static str,
        pub csv_col_command: &'static str,
        pub csv_col_protocol: &'static str,
        pub csv_col_local_addr: &'static str,
        pub csv_col_local_port: &'static str,
        pub csv_col_process: &'static str,

        // watch.rs
        pub watch_file_open_failed: &'static str,
        pub watch_file_meta_failed: &'static str,
        pub watch_file_invalid_type_or_size: &'static str,
        pub watch_file_incomplete_read: &'static str,
        pub watch_file_corrupt_or_unsupported: &'static str,
        pub watch_reason_cpu_high: &'static str,
        pub watch_reason_memory_tight: &'static str,
    }
}

string_group! {
    /// Runtime strings for `velt-win32`.
    pub struct Win32Strings {
        pub hotkey_unregister_failed: &'static str,
        pub hotkey_already_in_use: &'static str,
        pub hotkey_register_failed: &'static str,
        pub dialog_buffer_too_small: &'static str,
        pub dialog_failed_prefix: &'static str,
        pub dialog_failed_suffix: &'static str,
        pub filter_all_files: &'static str,
        pub filter_executables_and_scripts: &'static str,
        pub filter_csv: &'static str,
        pub filter_json_config: &'static str,
        pub title_pick_lock_files: &'static str,
        pub title_pick_startup_file: &'static str,
        pub title_export_csv: &'static str,
        pub title_export_config: &'static str,
        pub title_import_config: &'static str,
        pub title_pick_lock_folder: &'static str,
        pub err_lossless_path_read: &'static str,
        pub err_incomplete_path_read: &'static str,
        pub balloon_title_memory_clean: &'static str,
        pub err_invalid_single_instance_lock: &'static str,
        pub tray_tooltip: &'static str,
        pub tray_tooltip_pending: &'static str,
        pub tray_tooltip_mem_prefix: &'static str,
        pub tray_tooltip_anomalies_suffix: &'static str,
        pub err_drop_paths_incomplete: &'static str,
    }
}

string_group! {
    /// Tray and floating/taskbar popup menu labels.
    pub struct TrayStrings {
        pub open_hide_velt: &'static str,
        pub desktop_pill: &'static str,
        pub taskbar_display: &'static str,
        pub clean_memory_quick: &'static str,
        pub clean_memory_gentle: &'static str,
        pub clean_memory_deep: &'static str,
        pub flush_dns: &'static str,
        pub toggle_theme: &'static str,
        pub always_on_top: &'static str,
        pub exit_velt: &'static str,
        pub taskbar_pos_left: &'static str,
        pub taskbar_pos_right: &'static str,
        pub close_taskbar_display: &'static str,
        pub pill_style_compact: &'static str,
        pub pill_style_two_line: &'static str,
        pub pill_style_bar: &'static str,
        pub pill_opacity_100: &'static str,
        pub pill_opacity_92: &'static str,
        pub pill_opacity_82: &'static str,
        pub pill_opacity_72: &'static str,
        pub pill_lock_position: &'static str,
        pub close_desktop_pill: &'static str,
        pub taskbar_header_prefix: &'static str,
        pub pill_header_prefix: &'static str,
    }
}

string_group! {
    /// Runtime notices, toasts, confirmations, and CLI messages for `velt-app`.
    pub struct AppStrings {
        // main.rs status & settings warnings
        pub pending_sample: &'static str,
        pub settings_warn_load_failed: &'static str,
        pub settings_warn_no_data_dir: &'static str,
        pub settings_warn_save_failed: &'static str,
        pub settings_retry_no_data_dir: &'static str,
        pub settings_retry_original_readable: &'static str,
        pub settings_retry_original_unreadable: &'static str,
        pub settings_retry_original_missing: &'static str,
        pub settings_retry_save_failed: &'static str,
        pub settings_retry_submitted: &'static str,
        pub settings_saved: &'static str,
        pub notice_access_denied_f5: &'static str,
        pub notice_read_failed_f5: &'static str,
        pub notice_read_error_auto_retry: &'static str,
        pub hotkey_conflict_restore_failed: &'static str,

        // main.rs shutdown & persistence
        pub shutdown_save_worker_aborted: &'static str,
        pub shutdown_maint_worker_aborted: &'static str,
        pub shutdown_watch_prefix: &'static str,
        pub shutdown_rules_prefix: &'static str,
        pub shutdown_settings_prefix: &'static str,
        pub shutdown_partial_save_title: &'static str,

        // main.rs hunter / history / worker / updater
        pub hunter_selected_prefix: &'static str,
        pub hunter_selected_files_mid: &'static str,
        pub hunter_selected_folders_mid: &'static str,
        pub hunter_selected_suffix: &'static str,
        pub hunter_folder_mode_hint: &'static str,
        pub history_issue_memory_only_suffix: &'static str,
        pub history_save_failed_prefix: &'static str,
        pub worker_start_failed: &'static str,
        pub update_thread_start_failed_prefix: &'static str,
        pub update_manual_verify_suffix: &'static str,
        pub auto_update_failed_prefix: &'static str,
        pub pill_enabled: &'static str,
        pub pill_disabled: &'static str,
        pub taskbar_enabled: &'static str,
        pub taskbar_disabled: &'static str,
        pub task_queue_full: &'static str,
        pub bg_task_interrupted: &'static str,
        pub task_start_failed_prefix: &'static str,
        pub dns_flushed: &'static str,
        pub dns_flush_admin_required: &'static str,
        pub mem_clean_in_progress: &'static str,
        pub mem_clean_hotkey_freed_prefix: &'static str,
        pub mem_clean_partial_admin_suffix: &'static str,

        // main.rs window spy / detail / process actions
        pub process_fallback_name: &'static str,
        pub spy_locked_prefix: &'static str,
        pub spy_pending_confirm: &'static str,
        pub spy_exited_or_mismatch: &'static str,
        pub detail_pending_or_exited: &'static str,
        pub detail_service_unavailable: &'static str,
        pub handles_loading: &'static str,
        pub handles_updating: &'static str,
        pub handles_service_unavailable: &'static str,
        pub pid_terminated_prefix: &'static str,
        pub pid_resumed_prefix: &'static str,
        pub pid_suspended_prefix: &'static str,
        pub hunter_enter_valid_path: &'static str,
        pub hunter_targets_suffix: &'static str,
        pub hunter_scanning_prefix: &'static str,
        pub hunter_scanning_suffix: &'static str,
        pub already_elevated: &'static str,
        pub palette_select_port_first: &'static str,
        pub service_running_prefix: &'static str,
        pub service_running_suffix: &'static str,
        pub service_executed_prefix: &'static str,
        pub eco_enabled_count_prefix: &'static str,
        pub eco_enabled_count_suffix: &'static str,
        pub trimmed_ws_count_prefix: &'static str,
        pub trimmed_ws_count_suffix: &'static str,
        pub theme_switched_dark: &'static str,
        pub theme_switched_light: &'static str,
        pub uac_requesting: &'static str,
        pub uac_cancelled_or_failed: &'static str,
        pub clipboard_too_long: &'static str,
        pub clipboard_invalid_unicode: &'static str,
        pub clipboard_nothing_to_copy: &'static str,
        pub clipboard_changed_not_overwritten: &'static str,
        pub clipboard_copy_unconfirmed: &'static str,
        pub takeover_temporarily_unavailable: &'static str,
        pub watch_issue_memory_only_suffix: &'static str,
        pub settings_alert_retry_hint_suffix: &'static str,
        pub spy_window_process_unknown: &'static str,
        pub spy_drag_hint: &'static str,
        pub hotkey_queue_full: &'static str,
        pub clipboard_unavailable_kept: &'static str,
        pub refresh_requested: &'static str,
        pub port_multiple_matches: &'static str,
        pub port_no_matching_process: &'static str,
        pub hunter_no_lockers_suffix: &'static str,
        pub hunter_locked_by_mid: &'static str,
        pub hunter_locked_count_mid: &'static str,
        pub hunter_locked_count_suffix: &'static str,
        pub copied_file_sha256: &'static str,
        pub settings_save_failed_session_only: &'static str,
        pub alert_batch_prefix: &'static str,
        pub alert_batch_suffix: &'static str,
        pub copied_process_path: &'static str,
        pub detail_target_exited: &'static str,
        pub detail_target_exited_toast: &'static str,
        pub settings_save_failed_retry_hint: &'static str,
        pub rules_save_failed_retry_exit: &'static str,
        pub watch_max_instances_prefix: &'static str,
        pub watch_max_instances_suffix: &'static str,
        pub watch_save_failed: &'static str,
        pub wait_chain_target_changed: &'static str,
        pub target_process_exited_or_hidden: &'static str,

        // main.rs CLI & startup dialogs
        pub cli_duplicate_arg: &'static str,
        pub cli_missing_value: &'static str,
        pub cli_taskmgr_mix_error: &'static str,
        pub cli_taskmgr_invalid_arg: &'static str,
        pub cli_invalid_takeover_pid: &'static str,
        pub cli_invalid_bounds: &'static str,
        pub cli_invalid_tab: &'static str,
        pub cli_unsupported_option: &'static str,
        pub cli_recover_must_be_alone: &'static str,
        pub startup_failed_title: &'static str,
        pub startup_failed_prefix: &'static str,
        pub startup_taskmgr_not_owned: &'static str,
        pub startup_taskmgr_open_failed: &'static str,
        pub startup_taskmgr_foreign: &'static str,
        pub startup_taskmgr_recover_failed_prefix: &'static str,
        pub startup_taskmgr_recover_failed_suffix: &'static str,
        pub cli_help_title: &'static str,
        pub cli_help_body: &'static str,
        pub updater_helper_args_invalid: &'static str,
        pub updater_manual_install_only: &'static str,
        pub cli_invalid_chars: &'static str,
        pub cli_arg_error_title: &'static str,
        pub recover_title: &'static str,
        pub recover_restored: &'static str,
        pub recover_not_needed: &'static str,
        pub recover_foreign: &'static str,
        pub recover_failed_title: &'static str,
        pub recover_failed_prefix: &'static str,
        pub single_instance_not_activated: &'static str,
        pub single_instance_lock_failed_prefix: &'static str,
        pub single_instance_lock_failed_suffix: &'static str,
        pub takeover_incomplete: &'static str,

        // actions/hunter.rs
        pub hunter_input_prompt: &'static str,
        pub port_matched_prefix: &'static str,
        pub port_matched_suffix: &'static str,
        pub copied_port_addr_prefix: &'static str,
        pub port_entry_not_found: &'static str,
        pub target_instance_exited_refresh_ports: &'static str,
        pub target_process_not_visible: &'static str,
        pub located_pid_prefix: &'static str,
        pub listening_port_cannot_disconnect: &'static str,
        pub copied_port_row: &'static str,

        // actions/memory.rs
        pub watch_stopped_process: &'static str,
        pub watch_removed_record: &'static str,
        pub auto_clean_threshold_on_prefix: &'static str,
        pub auto_clean_threshold_on_suffix: &'static str,
        pub auto_clean_threshold_off: &'static str,
        pub auto_clean_interval_on_prefix: &'static str,
        pub auto_clean_interval_on_suffix: &'static str,
        pub auto_clean_interval_off: &'static str,

        // actions/mod.rs & actions/navigation.rs
        pub action_unhandled_for_page: &'static str,
        pub explorer_restarted: &'static str,
        pub task_launched_prefix: &'static str,
        pub selected_adapter_fallback: &'static str,
        pub all_active_adapters: &'static str,
        pub net_monitor_switched_prefix: &'static str,
        pub csv_exported_prefix: &'static str,

        // actions/process.rs
        pub process_scope_changed: &'static str,
        pub proc_tree_terminated_prefix: &'static str,
        pub proc_tree_terminated_suffix: &'static str,
        pub proc_io_prio_set_prefix: &'static str,
        pub proc_io_prio_set_mid: &'static str,
        pub proc_mem_prio_set_prefix: &'static str,
        pub proc_mem_prio_set_mid: &'static str,
        pub watch_target_instance_changed: &'static str,
        pub watch_file_temp_only: &'static str,
        pub watch_locked_waiting_path: &'static str,
        pub watch_started_prefix: &'static str,
        pub watch_stopped_prefix: &'static str,
        pub watch_max_programs_reached: &'static str,
        pub thread_suspended_prefix: &'static str,
        pub thread_resumed_prefix: &'static str,
        pub open_proc_dir_failed: &'static str,
        pub path_query_start_failed: &'static str,
        pub exe_path_unavailable: &'static str,
        pub hash_lookup_opened: &'static str,
        pub copied_pid_prefix: &'static str,
        pub eco_mode_enabled_suffix: &'static str,
        pub eco_mode_disabled_suffix: &'static str,
        pub trimmed_pid_ws_fmt: &'static str,
        pub minidump_creating_prefix: &'static str,
        pub minidump_creating_suffix: &'static str,
        pub minidump_created_prefix: &'static str,
        pub wait_chain_analyzing: &'static str,
        pub process_already_exited: &'static str,
        pub anomaly_muted_session: &'static str,
        pub scope_changed_cancelled: &'static str,
        pub parent_pid_exited_prefix: &'static str,
        pub parent_pid_exited_suffix: &'static str,
        pub priority_updated_fmt: &'static str,
        pub debugger_attached_prefix: &'static str,
        pub debugger_not_configured_or_exited: &'static str,
        pub affinity_keep_one_core: &'static str,
        pub affinity_updated_fmt: &'static str,
        pub affinity_preset_applied_fmt: &'static str,
        pub copied_cmdline: &'static str,
        pub no_cmdline_to_copy: &'static str,
        pub affinity_mask_unavailable_fmt: &'static str,
        pub rule_prefilled_prefix: &'static str,
        pub rule_prefilled_suffix: &'static str,
        pub rule_fill_name_prompt: &'static str,
        pub window_pinned: &'static str,
        pub window_unpinned: &'static str,
        pub anomaly_filter_enabled: &'static str,
        pub anomaly_ignored_fmt: &'static str,
        pub copied_process_row: &'static str,
        pub window_centered: &'static str,

        // actions/services.rs
        pub admin_requested_retry: &'static str,
        pub admin_required_modify_startup: &'static str,
        pub startup_not_found: &'static str,
        pub startup_added_prefix: &'static str,
        pub startup_protected_disable_only: &'static str,
        pub startup_recycled_prefix: &'static str,
        pub startup_recycled_suffix: &'static str,
        pub startup_deleted_prefix: &'static str,
        pub admin_required_delete_startup: &'static str,
        pub startup_delete_cancelled: &'static str,
        pub service_not_found: &'static str,
        pub service_deleted_prefix: &'static str,
        pub service_protected_or_no_perm: &'static str,
        pub admin_required_delete_service: &'static str,
        pub open_startup_location_failed: &'static str,
        pub copied_startup_cmd: &'static str,
        pub session_disconnected_prefix: &'static str,
        pub session_logged_off_prefix: &'static str,
        pub service_prefix: &'static str,
        pub service_stopped_suffix: &'static str,
        pub service_started_suffix: &'static str,
        pub service_restarting_prefix: &'static str,
        pub service_restarting_suffix: &'static str,
        pub service_restarted_prefix: &'static str,
        pub admin_required_restart_service: &'static str,
        pub copied_startup_row: &'static str,
        pub copied_service_name: &'static str,
        pub copied_service_row: &'static str,

        // actions/settings.rs
        pub settings_hint_other_location: &'static str,
        pub settings_hint_check_perms: &'static str,
        pub settings_hint_reopen: &'static str,
        pub settings_action_failed_mid: &'static str,
        pub settings_action_failed_sep: &'static str,
        pub settings_hint_other_location_or_acct: &'static str,
        pub settings_hint_restart_admin: &'static str,
        pub settings_exe_path_failed_prefix: &'static str,
        pub settings_exe_path_failed_suffix: &'static str,
        pub settings_read_normal_autostart: &'static str,
        pub settings_change_normal_autostart: &'static str,
        pub settings_elevated_autostart_foreign: &'static str,
        pub settings_elevated_autostart_invalid: &'static str,
        pub settings_elevated_autostart_need_admin: &'static str,
        pub settings_autostart_foreign_unchanged: &'static str,
        pub settings_elevated_autostart_on: &'static str,
        pub settings_elevated_autostart_off: &'static str,
        pub settings_normal_autostart_on: &'static str,
        pub settings_normal_autostart_off: &'static str,
        pub settings_import_admin_confirm_body: &'static str,
        pub settings_import_admin_confirm_title: &'static str,
        pub settings_admin_default_unsaved: &'static str,
        pub settings_custom_accent_applied_prefix: &'static str,
        pub settings_custom_accent_invalid: &'static str,
        pub settings_refresh_rate_prefix: &'static str,
        pub settings_refresh_rate_suffix: &'static str,
        pub settings_always_on_top_on: &'static str,
        pub settings_always_on_top_off: &'static str,
        pub settings_trim_on_hide_on: &'static str,
        pub settings_trim_on_hide_off: &'static str,
        pub settings_hw_accel_on: &'static str,
        pub settings_hw_accel_off: &'static str,
        pub settings_pill_click_through_on: &'static str,
        pub settings_pill_click_through_off: &'static str,
        pub settings_taskbar_side_left: &'static str,
        pub settings_taskbar_side_center: &'static str,
        pub settings_taskbar_side_right: &'static str,
        pub settings_preset_dev: &'static str,
        pub settings_preset_gaming: &'static str,
        pub settings_preset_balanced: &'static str,
        pub settings_preset_applied_prefix: &'static str,
        pub settings_exported_json: &'static str,
        pub settings_export_exists: &'static str,
        pub settings_export_failed: &'static str,
        pub settings_imported_admin_next_launch: &'static str,
        pub settings_import_invalid_format: &'static str,
        pub settings_import_read_failed: &'static str,
        pub settings_reset_defaults: &'static str,
        pub settings_autostart_acl_repaired: &'static str,
        pub settings_autostart_acl_not_needed: &'static str,
        pub settings_autostart_acl_foreign: &'static str,
        pub settings_autostart_acl_partial: &'static str,
        pub settings_cpu_utility_on: &'static str,
        pub settings_cpu_utility_off: &'static str,
        pub settings_taskmgr_replaced: &'static str,
        pub settings_taskmgr_foreign_unchanged: &'static str,
        pub settings_taskmgr_restored: &'static str,
        pub settings_taskmgr_uac_requested: &'static str,
        pub settings_taskmgr_need_admin: &'static str,
        pub settings_taskmgr_foreign_close_first: &'static str,
        pub settings_admin_default_on_saved: &'static str,
        pub settings_admin_default_off_saved: &'static str,
        pub settings_rule_enter_name: &'static str,
        pub settings_rule_limit_reached: &'static str,
        pub settings_rule_invalid_mem_mb: &'static str,
        pub settings_rule_added_prefix: &'static str,
        pub settings_rule_deleted_prefix: &'static str,
        pub settings_anomaly_detection_on: &'static str,
        pub settings_anomaly_detection_off: &'static str,
        pub settings_hover_pause_sort_on: &'static str,
        pub settings_hover_pause_sort_off: &'static str,
        pub settings_byte_unit_legacy: &'static str,
        pub settings_byte_unit_iec: &'static str,
        pub settings_byte_unit_si: &'static str,
        pub settings_byte_unit_switched_prefix: &'static str,
        pub settings_proc_cols_reset: &'static str,
        pub settings_leak_restored_prefix: &'static str,
        pub settings_leak_ignored_cleared: &'static str,
    }
}

string_group! {
    /// Action error prefixes used with `fmt_err`.
    pub struct ErrorStrings {
        pub flush_dns_failed: &'static str,
        pub terminate_failed: &'static str,
        pub action_failed: &'static str,
        pub service_action_failed: &'static str,
        pub read_page_failed: &'static str,
        pub wait_chain_failed: &'static str,
        pub restart_explorer_failed: &'static str,
        pub launch_failed: &'static str,
        pub terminate_tree_failed: &'static str,
        pub set_io_prio_failed: &'static str,
        pub set_mem_prio_failed: &'static str,
        pub suspend_thread_failed: &'static str,
        pub resume_thread_failed: &'static str,
        pub sha256_failed: &'static str,
        pub open_browser_failed: &'static str,
        pub set_eco_mode_failed: &'static str,
        pub trim_ws_failed: &'static str,
        pub create_dump_failed: &'static str,
        pub set_priority_failed: &'static str,
        pub attach_debugger_failed: &'static str,
        pub set_affinity_failed: &'static str,
        pub pin_window_failed: &'static str,
        pub center_window_failed: &'static str,
        pub modify_startup_failed: &'static str,
        pub add_startup_failed: &'static str,
        pub delete_startup_failed: &'static str,
        pub delete_service_failed: &'static str,
        pub disconnect_session_failed: &'static str,
        pub logoff_session_failed: &'static str,
        pub restart_service_failed: &'static str,
        pub change_taskmgr_failed: &'static str,
        pub export_csv_failed: &'static str,
    }
}

string_group! {
    /// UI strings for the Settings tab (`crates/velt-ui/src/tabs/settings.rs`).
    pub struct UiSettingsStrings {
        pub group_language: &'static str,
        pub row_language_title: &'static str,
        pub row_language_desc: &'static str,
        pub lang_follow_system: &'static str,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_lang_id_maps_chinese_and_non_chinese_correctly() {
        assert_eq!(resolve_lang_id(0x0804), ResolvedLang::ZhCn); // zh-CN
        assert_eq!(resolve_lang_id(0x0404), ResolvedLang::ZhCn); // zh-TW
        assert_eq!(resolve_lang_id(0x0C04), ResolvedLang::ZhCn); // zh-HK
        assert_eq!(resolve_lang_id(0x0409), ResolvedLang::EnUs); // en-US
        assert_eq!(resolve_lang_id(0x0411), ResolvedLang::EnUs); // ja-JP
        assert_eq!(resolve_lang_id(0x0407), ResolvedLang::EnUs); // de-DE
    }

    #[test]
    fn language_roundtrip_and_unknown_fallback() {
        assert_eq!(Language::Auto.as_str(), "auto");
        assert_eq!(Language::ZhCn.as_str(), "zh-CN");
        assert_eq!(Language::EnUs.as_str(), "en-US");
        assert_eq!(Language::parse("auto"), Language::Auto);
        assert_eq!(Language::parse("zh-CN"), Language::ZhCn);
        assert_eq!(Language::parse("\"en-US\""), Language::EnUs);
        assert_eq!(Language::parse("fr-FR"), Language::Auto);
        assert_eq!(Language::parse(""), Language::Auto);
    }

    #[test]
    fn supported_languages_metadata_is_complete() {
        assert_eq!(SUPPORTED_LANGUAGES.len(), 2);
        for meta in SUPPORTED_LANGUAGES {
            assert!(!meta.code.is_empty());
            assert!(!meta.native_name.is_empty());
            assert!(!meta.dwrite_locale.is_empty());
            assert!(!meta.ui_font.is_empty());
        }
        assert_eq!(ResolvedLang::ZhCn.meta().code, "zh-CN");
        assert_eq!(ResolvedLang::EnUs.meta().code, "en-US");
    }

    #[test]
    fn all_locale_tables_have_no_empty_fields() {
        ZH_CN.assert_all_non_empty();
        EN_US.assert_all_non_empty();
    }

    #[test]
    fn en_us_table_contains_no_cjk_characters() {
        EN_US.assert_all_no_cjk();
    }

    #[test]
    fn atomic_language_switching_returns_matching_table() {
        let prev = current_lang();
        assert_eq!(apply_language_setting(Language::EnUs), ResolvedLang::EnUs);
        assert_eq!(current_lang(), ResolvedLang::EnUs);
        assert_eq!(strings().win32.tray_tooltip, EN_US.win32.tray_tooltip);
        assert_eq!(apply_language_setting(Language::ZhCn), ResolvedLang::ZhCn);
        assert_eq!(current_lang(), ResolvedLang::ZhCn);
        assert_eq!(strings().win32.tray_tooltip, ZH_CN.win32.tray_tooltip);
        set_current_lang(prev);
    }
}
