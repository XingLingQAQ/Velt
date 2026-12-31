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

/// Returns `true` when the active UI language is English (US).
///
/// Keeps call sites free of `ResolvedLang` comparisons; use this instead of
/// `current_lang() == ResolvedLang::EnUs` for language-dependent formatting.
#[inline]
pub fn is_en() -> bool {
    current_lang() == ResolvedLang::EnUs
}

/// Returns `zh` for Chinese or `en` for English according to the active UI language.
///
/// Argument order is always `(zh, en)` so every call site stays unambiguous.
#[inline]
pub fn choose(zh: &'static str, en: &'static str) -> &'static str {
    if is_en() { en } else { zh }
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
    pub ui_theme: UiThemeStrings,
    pub ui_pill: UiPillStrings,
    pub ui_nav: UiNavStrings,
    pub ui_modals: UiModalsStrings,
    pub ui_startup: UiStartupStrings,
    pub ui_users: UiUsersStrings,
    pub ui_services: UiServicesStrings,
    pub ui_hunter: UiHunterStrings,
    pub ui_memory: UiMemoryStrings,
    pub ui_history: UiHistoryStrings,
    pub ui_performance: UiPerformanceStrings,
    pub ui_processes: UiProcessesStrings,
    pub ui_accessibility: UiAccessibilityStrings,
    pub ui_settings: UiSettingsStrings,
    pub onboarding: OnboardingStrings,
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
        self.ui_theme.assert_non_empty("ui_theme");
        self.ui_pill.assert_non_empty("ui_pill");
        self.ui_nav.assert_non_empty("ui_nav");
        self.ui_modals.assert_non_empty("ui_modals");
        self.ui_startup.assert_non_empty("ui_startup");
        self.ui_users.assert_non_empty("ui_users");
        self.ui_services.assert_non_empty("ui_services");
        self.ui_hunter.assert_non_empty("ui_hunter");
        self.ui_memory.assert_non_empty("ui_memory");
        self.ui_history.assert_non_empty("ui_history");
        self.ui_performance.assert_non_empty("ui_performance");
        self.ui_processes.assert_non_empty("ui_processes");
        self.ui_accessibility.assert_non_empty("ui_accessibility");
        self.ui_settings.assert_non_empty("ui_settings");
        self.onboarding.assert_non_empty("onboarding");
    }

    pub(crate) fn assert_all_no_cjk(&self) {
        self.common.assert_no_cjk("common");
        self.core.assert_no_cjk("core");
        self.state.assert_no_cjk("state");
        self.win32.assert_no_cjk("win32");
        self.tray.assert_no_cjk("tray");
        self.app.assert_no_cjk("app");
        self.errors.assert_no_cjk("errors");
        self.ui_theme.assert_no_cjk("ui_theme");
        self.ui_pill.assert_no_cjk("ui_pill");
        self.ui_nav.assert_no_cjk("ui_nav");
        self.ui_modals.assert_no_cjk("ui_modals");
        self.ui_startup.assert_no_cjk("ui_startup");
        self.ui_users.assert_no_cjk("ui_users");
        self.ui_services.assert_no_cjk("ui_services");
        self.ui_hunter.assert_no_cjk("ui_hunter");
        self.ui_memory.assert_no_cjk("ui_memory");
        self.ui_history.assert_no_cjk("ui_history");
        self.ui_performance.assert_no_cjk("ui_performance");
        self.ui_processes.assert_no_cjk("ui_processes");
        self.ui_accessibility.assert_no_cjk("ui_accessibility");
        self.ui_settings.assert_no_cjk("ui_settings");
        self.onboarding.assert_no_cjk("onboarding");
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
        pub updater_untrusted_url: &'static str,
        pub updater_checksum_missing: &'static str,
        pub updater_checksum_http_prefix: &'static str,
        pub updater_checksum_entry_missing: &'static str,
        pub updater_checksum_mismatch: &'static str,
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
        pub webview2_suffix: &'static str,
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
        pub hunter_query_unavailable: &'static str,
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
        pub copied_working_directory: &'static str,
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
        pub service_start_requested_suffix: &'static str,
        pub service_start_not_running_suffix: &'static str,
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
        pub settings_taskmgr_uac_cancelled: &'static str,
        pub settings_taskmgr_verify_failed: &'static str,
        pub settings_taskmgr_timed_out: &'static str,
        pub settings_taskmgr_denied: &'static str,
        pub settings_taskmgr_helper_failed: &'static str,
        pub settings_taskmgr_helper_exit: &'static str,
        pub settings_taskmgr_read_failed: &'static str,
        pub settings_taskmgr_refreshed: &'static str,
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
    /// UI strings for theme accents and render backends.
    pub struct UiThemeStrings {
        pub render_hardware: &'static str,
        pub render_software: &'static str,
        pub accent_mono: &'static str,
        pub accent_cobalt: &'static str,
        pub accent_emerald: &'static str,
        pub accent_orange: &'static str,
        pub accent_multi: &'static str,
        pub accent_violet: &'static str,
        pub accent_custom: &'static str,
    }
}

string_group! {
    /// UI strings for floating pill and taskbar display.
    pub struct UiPillStrings {
        pub style_compact: &'static str,
        pub style_card: &'static str,
        pub style_micro: &'static str,
        pub style_ring: &'static str,
        pub clean_memory_btn: &'static str,
        pub mem_short: &'static str,
        pub brand_gauge: &'static str,
    }
}

string_group! {
    /// UI strings for navigation, search, command palette, and update banner.
    pub struct UiNavStrings {
        pub tab_processes: &'static str,
        pub tab_performance: &'static str,
        pub tab_startup: &'static str,
        pub tab_users: &'static str,
        pub tab_services: &'static str,
        pub tab_hunter: &'static str,
        pub tab_memory: &'static str,
        pub tab_plus: &'static str,
        pub tab_settings: &'static str,
        pub section_monitoring: &'static str,
        pub section_utilities: &'static str,
        pub badge_new_version: &'static str,
        pub exit_compact: &'static str,
        pub enter_compact: &'static str,
        pub btn_run_new_task: &'static str,
        pub search_processes_placeholder: &'static str,
        pub search_hunter_placeholder: &'static str,
        pub search_services_placeholder: &'static str,
        pub search_users_placeholder: &'static str,
        pub search_default_placeholder: &'static str,
        pub toast_hotkey_need_modifier: &'static str,
        pub toast_startup_missing: &'static str,
        pub toast_service_missing: &'static str,
        pub toast_user_session_unverified: &'static str,
        pub anomaly_chip_view: &'static str,
        pub details_f8: &'static str,
        pub update_new_version_title: &'static str,
        pub update_channel_beta: &'static str,
        pub update_channel_stable: &'static str,
        pub update_note_downloading: &'static str,
        pub update_note_ready: &'static str,
        pub update_note_default: &'static str,
        pub update_btn_changelog: &'static str,
        pub update_btn_skip: &'static str,
        pub update_btn_downloading: &'static str,
        pub update_btn_update_now: &'static str,
        pub update_btn_manual_install: &'static str,
        pub update_btn_release_page: &'static str,
        pub palette_kill_cmd: &'static str,
        pub palette_kill_desc: &'static str,
        pub palette_lock_desc: &'static str,
        pub palette_svc_desc: &'static str,
        pub palette_eco_desc: &'static str,
        pub palette_trim_desc: &'static str,
        pub palette_clean_gentle_desc: &'static str,
        pub palette_clean_deep_desc: &'static str,
        pub palette_dns_desc: &'static str,
        pub palette_theme_dark_desc: &'static str,
        pub palette_theme_light_desc: &'static str,
        pub palette_run_desc: &'static str,
        pub palette_restart_explorer_desc: &'static str,
        pub palette_tab_proc_cmd: &'static str,
        pub palette_tab_proc_desc: &'static str,
        pub palette_tab_perf_cmd: &'static str,
        pub palette_tab_perf_desc: &'static str,
        pub palette_tab_svc_cmd: &'static str,
        pub palette_tab_svc_desc: &'static str,
        pub palette_tab_users_cmd: &'static str,
        pub palette_tab_users_desc: &'static str,
        pub palette_tab_settings_cmd: &'static str,
        pub palette_tab_settings_desc: &'static str,
        pub palette_inspect_desc: &'static str,
        pub palette_placeholder: &'static str,
        pub palette_footer_hint: &'static str,
    }
}

string_group! {
    /// UI strings for modal dialogs, confirmations, and recent messages overlay.
    pub struct UiModalsStrings {
        pub run_title: &'static str,
        pub run_desc: &'static str,
        pub run_placeholder: &'static str,
        pub run_as_admin: &'static str,
        pub btn_cancel: &'static str,
        pub btn_ok: &'static str,
        pub btn_close: &'static str,
        pub btn_done: &'static str,
        pub btn_reset_default: &'static str,
        pub restart_explorer_title: &'static str,
        pub restart_explorer_desc: &'static str,
        pub restart_explorer_confirm: &'static str,
        pub col_picker_title: &'static str,
        pub col_picker_desc: &'static str,
        pub end_tree_warn: &'static str,
        pub end_proc_warn: &'static str,
        pub end_tree_title: &'static str,
        pub end_proc_title: &'static str,
        pub end_proc_confirm: &'static str,
        pub end_proc_meta_instance: &'static str,
        pub end_proc_meta_procs: &'static str,
        pub end_proc_meta_ports: &'static str,
        pub logoff_warn_prefix: &'static str,
        pub logoff_session_label: &'static str,
        pub logoff_title: &'static str,
        pub logoff_confirm: &'static str,
        pub delete_service_warn: &'static str,
        pub delete_service_title: &'static str,
        pub delete_confirm: &'static str,
        pub delete_startup_folder_warn: &'static str,
        pub delete_startup_reg_warn: &'static str,
        pub delete_startup_title: &'static str,
        pub confirm_target_pager_prefix: &'static str,
        pub confirm_target_pager_suffix: &'static str,
        pub wait_chain_title_prefix: &'static str,
        pub wait_chain_checked: &'static str,
        pub wait_chain_failed: &'static str,
        pub wait_chain_unchecked: &'static str,
        pub wait_chain_empty: &'static str,
        pub wait_chain_deadlock: &'static str,
        pub close_title: &'static str,
        pub close_desc: &'static str,
        pub close_remember: &'static str,
        pub close_minimize_tray: &'static str,
        pub close_exit_now: &'static str,
        pub recent_msg_title: &'static str,
        pub recent_msg_copied: &'static str,
        pub recent_msg_copy_failed: &'static str,
        pub recent_msg_copy_hint: &'static str,
        pub recent_msg_copy_btn: &'static str,
        pub recent_msg_close_hint: &'static str,
        pub recent_msg_pager_msg: &'static str,
        pub recent_msg_pager_page: &'static str,
    }
}

string_group! {
    /// UI strings for the Startup Apps tab.
    pub struct UiStartupStrings {
        pub impact_high: &'static str,
        pub impact_medium: &'static str,
        pub impact_low: &'static str,
        pub title: &'static str,
        pub subtitle: &'static str,
        pub enabled_suffix: &'static str,
        pub btn_export_csv: &'static str,
        pub btn_add_startup: &'static str,
        pub col_app: &'static str,
        pub col_command: &'static str,
        pub col_impact: &'static str,
        pub col_source: &'static str,
        pub col_status: &'static str,
        pub source_startup_folder: &'static str,
    }
}

string_group! {
    /// UI strings for the Users & Sessions tab.
    pub struct UiUsersStrings {
        pub loading_sessions: &'static str,
        pub session_read_failed: &'static str,
        pub session_read_retry: &'static str,
        pub sessions_suffix: &'static str,
        pub title: &'static str,
        pub subtitle: &'static str,
        pub col_user: &'static str,
        pub col_session: &'static str,
        pub col_status: &'static str,
        pub col_memory: &'static str,
        pub col_actions: &'static str,
        pub proc_count_suffix: &'static str,
        pub state_active: &'static str,
        pub state_connected: &'static str,
        pub state_disconnected: &'static str,
        pub state_idle: &'static str,
        pub state_listen: &'static str,
        pub state_other: &'static str,
        pub btn_disconnect: &'static str,
        pub btn_logoff: &'static str,
    }
}

string_group! {
    /// UI strings for the Windows Services tab.
    pub struct UiServicesStrings {
        pub title: &'static str,
        pub subtitle: &'static str,
        pub running_suffix: &'static str,
        pub btn_export_csv: &'static str,
        pub col_name: &'static str,
        pub col_description: &'static str,
        pub col_status: &'static str,
        pub col_start_type: &'static str,
        pub col_actions: &'static str,
        pub status_running: &'static str,
        pub status_stopped: &'static str,
        pub status_paused: &'static str,
        pub status_start_pending: &'static str,
        pub status_stop_pending: &'static str,
        pub status_other: &'static str,
        pub start_auto: &'static str,
        pub start_auto_delayed: &'static str,
        pub start_manual: &'static str,
        pub start_disabled: &'static str,
        pub start_boot: &'static str,
        pub start_system: &'static str,
        pub start_unknown: &'static str,
        pub btn_stop: &'static str,
        pub btn_start: &'static str,
        pub btn_restart: &'static str,
    }
}

string_group! {
    /// UI strings for the Locks & Ports (Hunter) tab.
    pub struct UiHunterStrings {
        pub ports_unavailable: &'static str,
        pub ports_waiting: &'static str,
        pub ports_empty_all: &'static str,
        pub ports_empty_filtered: &'static str,
        pub lockers_suffix: &'static str,
        pub endpoints_suffix: &'static str,
        pub title: &'static str,
        pub subtitle: &'static str,
        pub mode_file: &'static str,
        pub mode_port: &'static str,
        pub hint_file_drop: &'static str,
        pub btn_pick_folder: &'static str,
        pub btn_pick_file: &'static str,
        pub hint_port_filter: &'static str,
        pub file_placeholder: &'static str,
        pub btn_check_locks: &'static str,
        pub file_drop_tip: &'static str,
        pub port_placeholder: &'static str,
        pub btn_query_port: &'static str,
        pub common_ports: &'static str,
        pub btn_flush_dns: &'static str,
        pub btn_group_by_app: &'static str,
        pub filter_all_proto: &'static str,
        pub filter_all_state: &'static str,
        pub col_process: &'static str,
        pub col_type_status: &'static str,
        pub col_full_path: &'static str,
        pub col_actions: &'static str,
        pub query_failed_prefix: &'static str,
        pub file_empty_hint: &'static str,
        pub file_no_lockers: &'static str,
        pub status_suspended: &'static str,
        pub btn_view_details: &'static str,
        pub btn_end_task: &'static str,
        pub col_proto: &'static str,
        pub col_local_addr: &'static str,
        pub col_state: &'static str,
        pub col_owner_proc: &'static str,
        pub group_conns_suffix: &'static str,
        pub btn_end_locker: &'static str,
        pub btn_protected: &'static str,
        pub btn_unverified: &'static str,
        pub toast_port_missing: &'static str,
    }
}

string_group! {
    /// UI strings for the Memory Cleaner tab.
    pub struct UiMemoryStrings {
        pub hotkey_prefix: &'static str,
        pub title: &'static str,
        pub subtitle: &'static str,
        pub card_physical: &'static str,
        pub used_prefix: &'static str,
        pub avail_mid: &'static str,
        pub card_commit: &'static str,
        pub committed_prefix: &'static str,
        pub card_cache_pool: &'static str,
        pub file_cache_prefix: &'static str,
        pub paged_pool_prefix: &'static str,
        pub nonpaged_pool_prefix: &'static str,
        pub btn_clean_now: &'static str,
        pub last_freed_prefix: &'static str,
        pub session_total_mid: &'static str,
        pub section_targets: &'static str,
        pub preset_gentle: &'static str,
        pub preset_deep: &'static str,
        pub preset_ws_only: &'static str,
        pub target_ws_title: &'static str,
        pub target_ws_desc: &'static str,
        pub target_low_standby_title: &'static str,
        pub target_low_standby_desc: &'static str,
        pub target_full_standby_title: &'static str,
        pub target_full_standby_desc: &'static str,
        pub target_combine_title: &'static str,
        pub target_combine_desc: &'static str,
        pub target_file_cache_title: &'static str,
        pub target_file_cache_desc: &'static str,
        pub target_modified_title: &'static str,
        pub target_modified_desc: &'static str,
        pub badge_safe: &'static str,
        pub badge_aggressive: &'static str,
        pub section_auto: &'static str,
        pub auto_threshold_title: &'static str,
        pub auto_threshold_desc: &'static str,
        pub auto_interval_title: &'static str,
        pub auto_interval_desc: &'static str,
        pub opt_off: &'static str,
        pub opt_15m: &'static str,
        pub opt_30m: &'static str,
        pub opt_60m: &'static str,
        pub section_recent: &'static str,
        pub empty_history: &'static str,
        pub freed_prefix: &'static str,
        pub trimmed_label: &'static str,
    }
}

string_group! {
    /// UI strings for the History & Process Watch views.
    pub struct UiHistoryStrings {
        pub subview_heatmap: &'static str,
        pub subview_watch: &'static str,
        pub btn_back_overview: &'static str,
        pub title: &'static str,
        pub subtitle: &'static str,
        pub btn_reset_zoom: &'static str,
        pub win_24h: &'static str,
        pub win_7d: &'static str,
        pub win_7d_short: &'static str,
        pub win_24h_short: &'static str,
        pub metric_cpu: &'static str,
        pub metric_memory: &'static str,
        pub metric_disk: &'static str,
        pub metric_network: &'static str,
        pub chart_title_prefix: &'static str,
        pub chart_title_suffix: &'static str,
        pub stats_empty: &'static str,
        pub stats_avg: &'static str,
        pub stats_peak: &'static str,
        pub tab_memory: &'static str,
        pub tab_disk: &'static str,
        pub tab_network: &'static str,
        pub empty_no_samples: &'static str,
        pub empty_zoom_hint: &'static str,
        pub empty_interval_hint: &'static str,
        pub heatmap_title: &'static str,
        pub heatmap_no_sample: &'static str,
        pub heatmap_avg_mid: &'static str,
        pub heatmap_peak_mid: &'static str,
        pub heatmap_samples_suffix: &'static str,
        pub heatmap_hover_hint: &'static str,
        pub axis_30d_ago: &'static str,
        pub axis_15d_ago: &'static str,
        pub axis_today: &'static str,
        pub watch_title: &'static str,
        pub watch_retention_prefix: &'static str,
        pub watch_retention_suffix: &'static str,
        pub watch_empty: &'static str,
        pub watch_runs_mid: &'static str,
        pub watch_cpu_avg: &'static str,
        pub watch_peak_slash: &'static str,
        pub watch_mem_peak: &'static str,
        pub status_running: &'static str,
        pub status_exited: &'static str,
        pub heatmap_summary_prefix: &'static str,
        pub heatmap_summary_days: &'static str,
        pub heatmap_summary_hours: &'static str,
        pub heatmap_summary_anomalies: &'static str,
        pub heatmap_no_record: &'static str,
        pub heatmap_detail_cpu: &'static str,
        pub heatmap_detail_peak: &'static str,
        pub heatmap_detail_mem: &'static str,
        pub heatmap_detail_samples: &'static str,
        pub heatmap_axis_hint: &'static str,
        pub anomalies_title: &'static str,
        pub anomalies_empty: &'static str,
        pub anomaly_peak: &'static str,
        pub anomaly_avg: &'static str,
        pub anomaly_duration_prefix: &'static str,
        pub anomaly_duration_suffix: &'static str,
        pub btn_locate_range: &'static str,
        pub watch_detail_empty: &'static str,
        pub btn_stop_watch: &'static str,
        pub btn_remove_record: &'static str,
        pub watch_waiting_start: &'static str,
        pub watch_no_records: &'static str,
        pub watch_metric_mem: &'static str,
        pub watch_metric_disk: &'static str,
        pub watch_metric_threads: &'static str,
        pub watch_metric_handles: &'static str,
        pub watch_instance_prefix: &'static str,
        pub watch_compare_prefix: &'static str,
        pub watch_cpu_peak: &'static str,
        pub watch_avg_slash: &'static str,
        pub watch_mem_peak_mid: &'static str,
        pub watch_gpu_peak_mid: &'static str,
        pub watch_th_peak_mid: &'static str,
        pub watch_compare_hint: &'static str,
        pub btn_uncompare: &'static str,
        pub btn_compare: &'static str,
    }
}

string_group! {
    /// UI strings for the Performance tab.
    pub struct UiPerformanceStrings {
        pub gpu_history_label: &'static str,
        pub ports_count_suffix: &'static str,
        pub devices_count_suffix: &'static str,
        pub not_sampled: &'static str,
        pub sample_failed: &'static str,
        pub pending_sample: &'static str,
        pub disconnected: &'static str,
        pub disabled: &'static str,
        pub unavailable: &'static str,
        pub unavailable_needs_privilege: &'static str,
        pub logical_cpu_pending: &'static str,
        pub logical_cpu_matrix_suffix: &'static str,
        pub selected_cpu_prefix: &'static str,
        pub waiting_cpu_sample: &'static str,
        pub initializing: &'static str,
        pub no_discrete_gpu: &'static str,
        pub cores_suffix: &'static str,
        pub net_selected_disconnected: &'static str,
        pub net_all_active: &'static str,
        pub history_every_60s: &'static str,
        pub history_points_suffix: &'static str,
        pub nav_history: &'static str,
        pub nav_memory: &'static str,
        pub nav_disk: &'static str,
        pub nav_network: &'static str,
        pub disk_total_sub: &'static str,
        pub section_hardware: &'static str,
        pub logical_cores_suffix: &'static str,
        pub collecting_cpu_info: &'static str,
        pub stat_est_freq: &'static str,
        pub stat_procs_threads: &'static str,
        pub stat_handles: &'static str,
        pub stat_uptime: &'static str,
        pub mem_header_prefix: &'static str,
        pub stat_in_use: &'static str,
        pub stat_available: &'static str,
        pub stat_committed: &'static str,
        pub stat_pools: &'static str,
        pub disk_header_prefix: &'static str,
        pub disk_header_all: &'static str,
        pub stat_active_time: &'static str,
        pub stat_read_speed: &'static str,
        pub stat_write_speed: &'static str,
        pub stat_total_io: &'static str,
        pub stat_queue_len: &'static str,
        pub stat_avg_latency: &'static str,
        pub disk_spec_interface: &'static str,
        pub disk_spec_transfer: &'static str,
        pub disk_spec_standard: &'static str,
        pub disk_spec_features: &'static str,
        pub feat_trim: &'static str,
        pub feat_write_cache: &'static str,
        pub feat_vwc: &'static str,
        pub feat_smart: &'static str,
        pub feat_ncq: &'static str,
        pub net_header_prefix: &'static str,
        pub net_header_disconnected: &'static str,
        pub net_header_all: &'static str,
        pub stat_download: &'static str,
        pub stat_upload: &'static str,
        pub stat_link_speed: &'static str,
        pub stat_listening_ports: &'static str,
        pub gpu_none_detected: &'static str,
        pub stat_dedicated_vram: &'static str,
        pub stat_shared_vram: &'static str,
        pub stat_core_temp: &'static str,
        pub stat_engine_peak: &'static str,
        pub stat_current_util: &'static str,
        pub stat_peak_60s: &'static str,
        pub stat_avg_60s: &'static str,
        pub stat_device_count: &'static str,
        pub last_60s: &'static str,
        pub cpu_sub_suffix: &'static str,
        pub seg_logical_cpu_prefix: &'static str,
        pub seg_overall_util: &'static str,
        pub est_freq_prefix: &'static str,
        pub base_freq_prefix: &'static str,
        pub cpu_source_utility: &'static str,
        pub cpu_source_time: &'static str,
        pub cpu_source_nt: &'static str,
        pub mem_sub_base: &'static str,
        pub mem_sub_commit_limit: &'static str,
        pub disk_sub: &'static str,
        pub all_disks: &'static str,
        pub disk_item_prefix: &'static str,
        pub seg_live_io: &'static str,
        pub seg_smart_health: &'static str,
        pub btn_reading: &'static str,
        pub btn_refresh_smart: &'static str,
        pub link_speed_prefix: &'static str,
        pub active_adapters_suffix: &'static str,
        pub all_adapters: &'static str,
        pub gpu_sub: &'static str,
        pub last_60s_per_sec: &'static str,
        pub chart_cpu_title: &'static str,
        pub chart_max_100: &'static str,
        pub chart_mem_title: &'static str,
        pub chart_peak_prefix: &'static str,
        pub chart_disk_title: &'static str,
        pub chart_net_title: &'static str,
        pub chart_default_title: &'static str,
        pub mem_comp_title: &'static str,
        pub mem_comp_in_use: &'static str,
        pub mem_comp_avail: &'static str,
        pub mem_seg_active: &'static str,
        pub mem_seg_compressed: &'static str,
        pub mem_seg_standby: &'static str,
        pub mem_seg_free: &'static str,
        pub logical_proc_suffix: &'static str,
        pub kv_kernel_user: &'static str,
        pub kv_topology: &'static str,
        pub kv_isa: &'static str,
        pub mem_in_use_uncompressed: &'static str,
        pub mem_in_use_colon: &'static str,
        pub mem_compressed_colon: &'static str,
        pub mem_sys_cache_mid: &'static str,
        pub mem_avail_mid: &'static str,
        pub mem_formula_note: &'static str,
        pub smart_loading: &'static str,
        pub smart_empty_hint: &'static str,
        pub smart_life_prefix: &'static str,
        pub smart_stat_health: &'static str,
        pub smart_stat_temp: &'static str,
        pub smart_stat_life: &'static str,
        pub smart_stat_power: &'static str,
        pub smart_stat_rw: &'static str,
        pub smart_stat_errors: &'static str,
        pub smart_hours_suffix: &'static str,
        pub smart_count_suffix: &'static str,
        pub smart_read_prefix: &'static str,
        pub smart_write_prefix: &'static str,
        pub smart_errors_suffix: &'static str,
        pub gpu_engine_3d: &'static str,
        pub gpu_engine_copy: &'static str,
        pub gpu_engine_video_decode: &'static str,
        pub gpu_engine_video_encode: &'static str,
        pub gpu_dedicated_mem: &'static str,
        pub gpu_shared_mem: &'static str,
        pub gpu_spec_temp: &'static str,
        pub gpu_spec_max_temp: &'static str,
        pub gpu_spec_core_clock: &'static str,
        pub gpu_spec_max_clock: &'static str,
        pub gpu_spec_mem_clock: &'static str,
        pub gpu_spec_power: &'static str,
        pub gpu_spec_driver_ver: &'static str,
        pub gpu_spec_driver_date: &'static str,
        pub gpu_spec_directx: &'static str,
        pub gpu_spec_engines: &'static str,
    }
}

string_group! {
    /// UI strings for the Processes tab, inspector, and context menus.
    pub struct UiProcessesStrings {
        pub action_trim_mem_oneclick: &'static str,
        pub action_wait_chain: &'static str,
        pub action_threads_handles: &'static str,
        pub action_view_proc: &'static str,
        pub resp_responding: &'static str,
        pub resp_not_responding: &'static str,
        pub extra_col_uptime: &'static str,
        pub extra_col_kernel_user: &'static str,
        pub extra_col_ctx_switches: &'static str,
        pub extra_col_hard_faults: &'static str,
        pub extra_col_paged_pool: &'static str,
        pub extra_col_nonpaged_pool: &'static str,
        pub extra_col_vram: &'static str,
        pub extra_col_shared_vram: &'static str,
        pub extra_col_cmdline: &'static str,
        pub extra_col_arch: &'static str,
        pub extra_col_elevated: &'static str,
        pub extra_col_file_ver: &'static str,
        pub extra_col_power: &'static str,
        pub anomaly_none_active: &'static str,
        pub anomaly_disabled: &'static str,
        pub btn_trim_mem: &'static str,
        pub btn_wait_chain_short: &'static str,
        pub btn_view_details: &'static str,
        pub fallback_proc_name: &'static str,
        pub anomaly_banner_prefix: &'static str,
        pub anomaly_banner_mid: &'static str,
        pub anomaly_ws_growth_prefix: &'static str,
        pub anomaly_ws_growth_mid: &'static str,
        pub anomaly_ws_growth_to: &'static str,
        pub btn_locate_proc: &'static str,
        pub net_admin_required: &'static str,
        pub net_live: &'static str,
        pub kpi_memory: &'static str,
        pub kpi_disk: &'static str,
        pub kpi_network: &'static str,
        pub btn_inspector: &'static str,
        pub btn_eco_mode: &'static str,
        pub btn_resume: &'static str,
        pub btn_suspend: &'static str,
        pub btn_end_task: &'static str,
        pub filter_all: &'static str,
        pub filter_app: &'static str,
        pub filter_bg: &'static str,
        pub filter_system: &'static str,
        pub filter_high: &'static str,
        pub btn_view_tree: &'static str,
        pub btn_view: &'static str,
        pub btn_anomaly: &'static str,
        pub badge_frozen: &'static str,
        pub badge_ctrl_frozen: &'static str,
        pub badge_sort_paused: &'static str,
        pub mode_simple: &'static str,
        pub mode_pro: &'static str,
        pub col_name: &'static str,
        pub col_name_match_mid: &'static str,
        pub col_name_unit_pro: &'static str,
        pub col_name_unit_simple: &'static str,
        pub col_status: &'static str,
        pub col_memory: &'static str,
        pub col_disk: &'static str,
        pub col_network: &'static str,
        pub col_threads: &'static str,
        pub col_ports: &'static str,
        pub ctx_title_columns: &'static str,
        pub anomaly_group_procs_mid: &'static str,
        pub anomaly_group_total_mid: &'static str,
        pub anomaly_group_total_suffix: &'static str,
        pub status_hung: &'static str,
        pub status_suspended: &'static str,
        pub status_eco: &'static str,
        pub status_running: &'static str,
        pub need_admin_short: &'static str,
        pub yes: &'static str,
        pub no: &'static str,
        pub menu_tree_view: &'static str,
        pub menu_col_status: &'static str,
        pub menu_col_disk: &'static str,
        pub menu_col_net: &'static str,
        pub menu_col_threads: &'static str,
        pub menu_run_new_task: &'static str,
        pub menu_restart_explorer: &'static str,
        pub menu_export_csv: &'static str,
        pub menu_more_columns: &'static str,
        pub menu_only_anomalies_checked: &'static str,
        pub menu_only_anomalies: &'static str,
        pub inspector_empty: &'static str,
        pub sig_path_suspicious: &'static str,
        pub sig_verified: &'static str,
        pub sig_unsigned: &'static str,
        pub sig_invalid: &'static str,
        pub sig_unknown: &'static str,
        pub sig_checking: &'static str,
        pub inspector_integrity_mid: &'static str,
        pub btn_watching: &'static str,
        pub btn_watch: &'static str,
        pub btn_end_tree: &'static str,
        pub tab_modules: &'static str,
        pub tab_overview: &'static str,
        pub tab_threads_handles: &'static str,
        pub inspector_loading: &'static str,
        pub inspector_net_gpu_pending: &'static str,
        pub sec_suffix: &'static str,
        pub recovery_hung_cond: &'static str,
        pub trigger_ge: &'static str,
        pub recover_le: &'static str,
        pub rule_prefix: &'static str,
        pub btn_muted_instance: &'static str,
        pub btn_mute_instance: &'static str,
        pub btn_ignore_app: &'static str,
        pub kv_user: &'static str,
        pub kv_session: &'static str,
        pub power_eco: &'static str,
        pub power_high: &'static str,
        pub power_medium: &'static str,
        pub power_low: &'static str,
        pub kv_power_impact: &'static str,
        pub kv_private_commit: &'static str,
        pub kv_cpu_ku: &'static str,
        pub kv_total_io: &'static str,
        pub kv_threads_handles: &'static str,
        pub kv_start_uptime: &'static str,
        pub kv_publisher_sig: &'static str,
        pub sig_verified_trusted: &'static str,
        pub sig_checking_ellipsis: &'static str,
        pub kv_webview_host: &'static str,
        pub kv_exe_path: &'static str,
        pub kv_working_directory: &'static str,
        pub cwd_unavailable: &'static str,
        pub cwd_denied: &'static str,
        pub cwd_unsupported: &'static str,
        pub copy_working_directory: &'static str,
        pub btn_copy: &'static str,
        pub btn_copy_sha256: &'static str,
        pub btn_query_hash: &'static str,
        pub prio_idle: &'static str,
        pub prio_below_normal: &'static str,
        pub prio_normal: &'static str,
        pub prio_above_normal: &'static str,
        pub prio_high: &'static str,
        pub prio_realtime: &'static str,
        pub label_cpu_prio: &'static str,
        pub label_io_prio: &'static str,
        pub io_very_low: &'static str,
        pub label_mem_prio: &'static str,
        pub mem_prio_1: &'static str,
        pub mem_prio_2: &'static str,
        pub mem_prio_3: &'static str,
        pub mem_prio_4: &'static str,
        pub mem_prio_5: &'static str,
        pub btn_create_dump: &'static str,
        pub btn_attach_debugger: &'static str,
        pub label_affinity: &'static str,
        pub affinity_all: &'static str,
        pub affinity_pcores: &'static str,
        pub affinity_ecores: &'static str,
        pub threads_header_prefix: &'static str,
        pub threads_col_hint: &'static str,
        pub threads_empty: &'static str,
        pub btn_pause_thread: &'static str,
        pub handles_header_prefix: &'static str,
        pub handles_empty: &'static str,
        pub modules_header_prefix: &'static str,
        pub modules_col_hint: &'static str,
        pub modules_empty: &'static str,
        pub ctx_choose_cols: &'static str,
        pub ctx_reset_cols: &'static str,
        pub ctx_resume_proc: &'static str,
        pub ctx_suspend_proc: &'static str,
        pub ctx_double_click: &'static str,
        pub ctx_collapse_children: &'static str,
        pub ctx_expand_children: &'static str,
        pub ctx_cpu_prio: &'static str,
        pub ctx_mem_prio: &'static str,
        pub ctx_cpu_affinity: &'static str,
        pub ctx_affinity_all_cores: &'static str,
        pub ctx_affinity_pcores: &'static str,
        pub ctx_affinity_ecores: &'static str,
        pub ctx_trim_ws: &'static str,
        pub ctx_add_watchdog: &'static str,
        pub ctx_sub_perf: &'static str,
        pub ctx_stop_watch: &'static str,
        pub ctx_watch_proc: &'static str,
        pub ctx_create_dump: &'static str,
        pub ctx_sub_diag: &'static str,
        pub ctx_copy_name: &'static str,
        pub ctx_copy_row_full: &'static str,
        pub ctx_copy_row: &'static str,
        pub ctx_copy_cmdline: &'static str,
        pub ctx_copy_path: &'static str,
        pub ctx_copy_pid: &'static str,
        pub ctx_unpin_win: &'static str,
        pub ctx_pin_win: &'static str,
        pub ctx_center_win: &'static str,
        pub ctx_sub_window: &'static str,
        pub ctx_open_location: &'static str,
        pub ctx_start_service: &'static str,
        pub ctx_stop_service: &'static str,
        pub ctx_restart_service: &'static str,
        pub ctx_delete_service: &'static str,
        pub ctx_disable_startup: &'static str,
        pub ctx_enable_startup: &'static str,
        pub ctx_copy_cmd: &'static str,
        pub ctx_delete_startup: &'static str,
        pub ctx_disable_only: &'static str,
        pub ctx_disconnect_session: &'static str,
        pub ctx_logoff_session: &'static str,
        pub ctx_locate_inspect: &'static str,
        pub ctx_copy_local_addr: &'static str,
        pub ctx_cannot_close_single_conn: &'static str,
        pub ctx_protected_or_unverified: &'static str,
    }
}

string_group! {
    /// UI strings for UI Automation (UIA) accessibility labels.
    pub struct UiAccessibilityStrings {
        pub state_checked: &'static str,
        pub state_unchecked: &'static str,
        pub state_selected: &'static str,
        pub state_expanded: &'static str,
        pub state_collapsed: &'static str,
        pub mode_simple: &'static str,
        pub mode_pro: &'static str,
        pub toggle_pause: &'static str,
        pub toggle_anomalies: &'static str,
        pub toggle_tree: &'static str,
        pub hist_cpu: &'static str,
        pub hist_mem: &'static str,
        pub hist_disk: &'static str,
        pub hist_net: &'static str,
        pub hist_7d: &'static str,
        pub hist_24h: &'static str,
        pub hunter_port_query: &'static str,
        pub hunter_file_check: &'static str,
        pub settings_pill: &'static str,
        pub settings_taskbar: &'static str,
        pub settings_fs_throttle: &'static str,
        pub settings_fs_silence: &'static str,
        pub settings_retry_save: &'static str,
        pub settings_clear_search: &'static str,
        pub search_clear: &'static str,
        pub settings_check_update: &'static str,
        pub ctx_menu_prefix: &'static str,
        pub palette_name: &'static str,
        pub restart_confirm_name: &'static str,
        pub wait_chain_prefix: &'static str,
        pub col_picker_name: &'static str,
        pub col_menu_name: &'static str,
        pub update_name: &'static str,
        pub confirm_end_prefix: &'static str,
        pub confirm_end_tree: &'static str,
        pub confirm_end_proc: &'static str,
        pub confirm_end_involves: &'static str,
        pub confirm_logoff_prefix: &'static str,
        pub confirm_logoff_suffix: &'static str,
        pub confirm_del_svc_prefix: &'static str,
        pub confirm_del_svc_suffix: &'static str,
        pub confirm_del_startup_prefix: &'static str,
        pub close_remember: &'static str,
        pub close_exit: &'static str,
        pub close_wait_chain: &'static str,
        pub run_input_name: &'static str,
        pub extra_col_fallback: &'static str,
        pub dismiss_update: &'static str,
        pub msg_content: &'static str,
        pub palette_input: &'static str,
        pub win_minimize: &'static str,
        pub win_restore: &'static str,
        pub win_maximize: &'static str,
        pub win_pin: &'static str,
        pub col_options: &'static str,
        pub input_search_proc: &'static str,
        pub input_search_settings: &'static str,
        pub input_custom_accent: &'static str,
        pub input_rule_proc: &'static str,
        pub input_mem_threshold: &'static str,
        pub perm_admin: &'static str,
        pub perm_standard: &'static str,
        pub default_perm_standard: &'static str,
        pub default_perm_admin: &'static str,
        pub unsaved_suffix: &'static str,
        pub group_procs_mid: &'static str,
        pub group_procs_suffix: &'static str,
    }
}

string_group! {
    /// UI strings for the Settings tab.
    pub struct UiSettingsStrings {
        pub group_language: &'static str,
        pub row_language_title: &'static str,
        pub row_language_desc: &'static str,
        pub lang_follow_system: &'static str,
        pub cat_appearance: &'static str,
        pub cat_floating_pill: &'static str,
        pub cat_taskbar_tray: &'static str,
        pub cat_monitoring: &'static str,
        pub cat_hotkeys: &'static str,
        pub cat_system: &'static str,
        pub cat_short_appearance: &'static str,
        pub cat_short_pill: &'static str,
        pub cat_short_taskbar: &'static str,
        pub cat_short_monitoring: &'static str,
        pub cat_short_hotkeys: &'static str,
        pub cat_short_system: &'static str,
        pub sub_appearance: &'static str,
        pub sub_floating_pill: &'static str,
        pub sub_taskbar_tray: &'static str,
        pub sub_monitoring: &'static str,
        pub sub_hotkeys: &'static str,
        pub sub_system: &'static str,
        pub elevate_label: &'static str,
        pub btn_retry: &'static str,
        pub btn_export: &'static str,
        pub search_results_prefix: &'static str,
        pub search_results_sub: &'static str,
        pub search_placeholder: &'static str,
        pub badge_on: &'static str,
        pub search_empty: &'static str,
        pub group_theme: &'static str,
        pub theme_light_title: &'static str,
        pub theme_light_desc: &'static str,
        pub theme_dark_title: &'static str,
        pub theme_dark_desc: &'static str,
        pub theme_system_title: &'static str,
        pub theme_system_desc: &'static str,
        pub group_accent: &'static str,
        pub group_accent_hint: &'static str,
        pub accent_custom_prefix: &'static str,
        pub accent_custom_default: &'static str,
        pub accent_multi_label: &'static str,
        pub custom_hex_label: &'static str,
        pub btn_apply: &'static str,
        pub group_typography: &'static str,
        pub row_font_scale_title: &'static str,
        pub row_font_scale_desc: &'static str,
        pub row_density_title: &'static str,
        pub row_density_desc: &'static str,
        pub density_compact: &'static str,
        pub density_standard: &'static str,
        pub density_comfortable: &'static str,
        pub unit_desc_legacy: &'static str,
        pub unit_desc_iec: &'static str,
        pub unit_desc_si: &'static str,
        pub row_byte_unit_title: &'static str,
        pub unit_legacy: &'static str,
        pub unit_iec: &'static str,
        pub unit_si: &'static str,
        pub pill_preview_title: &'static str,
        pub pill_preview_sub: &'static str,
        pub preview_light_bg: &'static str,
        pub preview_dark_bg: &'static str,
        pub pill_btn_hide: &'static str,
        pub pill_btn_show: &'static str,
        pub group_pill_style: &'static str,
        pub pill_desc_compact: &'static str,
        pub pill_desc_card: &'static str,
        pub pill_desc_micro: &'static str,
        pub pill_desc_ring: &'static str,
        pub group_pill_surface: &'static str,
        pub row_surface_title: &'static str,
        pub row_surface_desc: &'static str,
        pub surface_theme: &'static str,
        pub surface_frosted: &'static str,
        pub surface_obsidian: &'static str,
        pub row_opacity_title: &'static str,
        pub row_opacity_desc: &'static str,
        pub row_widget_density_title: &'static str,
        pub row_widget_density_desc: &'static str,
        pub widget_density_compact: &'static str,
        pub widget_density_standard: &'static str,
        pub widget_density_comfortable: &'static str,
        pub row_net_order_title: &'static str,
        pub row_net_order_desc: &'static str,
        pub net_order_upload_top: &'static str,
        pub net_order_download_top: &'static str,
        pub row_widget_labels_title: &'static str,
        pub row_widget_labels_desc: &'static str,
        pub row_pill_bars_title: &'static str,
        pub row_pill_bars_desc: &'static str,
        pub group_metric_order: &'static str,
        pub group_metric_order_hint: &'static str,
        pub metric_row_cpu: &'static str,
        pub metric_row_mem: &'static str,
        pub metric_row_net: &'static str,
        pub metric_row_gpu: &'static str,
        pub metric_row_disk: &'static str,
        pub metric_row_npu: &'static str,
        pub metric_row_temp: &'static str,
        pub metric_row_power: &'static str,
        pub metric_row_fan: &'static str,
        pub row_pill_metrics_title: &'static str,
        pub metric_mem: &'static str,
        pub metric_net: &'static str,
        pub metric_temp: &'static str,
        pub metric_bars: &'static str,
        pub group_pill_interact: &'static str,
        pub row_dblclick_title: &'static str,
        pub row_dblclick_desc: &'static str,
        pub dbl_open_main: &'static str,
        pub dbl_clean_mem: &'static str,
        pub dbl_cycle_style: &'static str,
        pub row_lock_pos_title: &'static str,
        pub row_lock_pos_desc: &'static str,
        pub row_snap_edge_title: &'static str,
        pub row_snap_edge_desc: &'static str,
        pub row_click_through_title: &'static str,
        pub row_click_through_desc: &'static str,
        pub group_taskbar: &'static str,
        pub group_taskbar_hint: &'static str,
        pub row_taskbar_enable_title: &'static str,
        pub row_taskbar_enable_desc: &'static str,
        pub row_taskbar_layout_title: &'static str,
        pub row_taskbar_layout_desc: &'static str,
        pub row_taskbar_font_scale_title: &'static str,
        pub row_taskbar_font_scale_desc: &'static str,
        pub layout_single: &'static str,
        pub layout_double: &'static str,
        pub layout_split: &'static str,
        pub row_taskbar_dock_title: &'static str,
        pub row_taskbar_dock_desc: &'static str,
        pub row_taskbar_monitor_title: &'static str,
        pub row_taskbar_monitor_desc: &'static str,
        pub monitor_slot_1: &'static str,
        pub monitor_slot_2: &'static str,
        pub monitor_slot_3: &'static str,
        pub monitor_slot_4: &'static str,
        pub dock_left: &'static str,
        pub dock_center: &'static str,
        pub dock_right: &'static str,
        pub row_taskbar_metrics_title: &'static str,
        pub taskbar_mem_prefix: &'static str,
        pub taskbar_disk_prefix: &'static str,
        pub taskbar_live_net: &'static str,
        pub row_taskbar_tray_preview_title: &'static str,
        pub row_taskbar_tray_preview_desc: &'static str,
        pub row_taskbar_auto_hide_title: &'static str,
        pub row_taskbar_auto_hide_desc: &'static str,
        pub group_tray_icon: &'static str,
        pub group_tray_icon_hint: &'static str,
        pub tray_app_title: &'static str,
        pub tray_app_desc: &'static str,
        pub tray_spark_title: &'static str,
        pub tray_spark_desc: &'static str,
        pub tray_bar_title: &'static str,
        pub tray_bar_desc: &'static str,
        pub tray_num_title: &'static str,
        pub tray_num_desc: &'static str,
        pub group_presets: &'static str,
        pub group_presets_hint: &'static str,
        pub preset_balanced_title: &'static str,
        pub preset_balanced_desc: &'static str,
        pub preset_dev_title: &'static str,
        pub preset_dev_desc: &'static str,
        pub preset_game_title: &'static str,
        pub preset_game_desc: &'static str,
        pub group_sampling: &'static str,
        pub row_interval_title: &'static str,
        pub row_interval_desc: &'static str,
        pub interval_05s: &'static str,
        pub interval_10s: &'static str,
        pub interval_20s: &'static str,
        pub row_cpu_utility_title: &'static str,
        pub row_cpu_utility_desc: &'static str,
        pub row_leak_title: &'static str,
        pub row_leak_desc: &'static str,
        pub row_cpu_alert_title: &'static str,
        pub row_cpu_alert_desc: &'static str,
        pub row_mem_alert_title: &'static str,
        pub row_mem_alert_desc: &'static str,
        pub group_fullscreen: &'static str,
        pub group_fullscreen_hint: &'static str,
        pub row_fs_hide_pill_title: &'static str,
        pub row_fs_hide_pill_desc: &'static str,
        pub row_fs_throttle_title: &'static str,
        pub row_fs_throttle_desc: &'static str,
        pub row_fs_silence_title: &'static str,
        pub row_fs_silence_desc: &'static str,
        pub watchdog_active_suffix: &'static str,
        pub group_watchdog: &'static str,
        pub rule_proc_placeholder: &'static str,
        pub rule_action_eco: &'static str,
        pub rule_action_below: &'static str,
        pub rule_action_mem_alert: &'static str,
        pub btn_add_rule: &'static str,
        pub rule_mem_threshold_label: &'static str,
        pub rule_mem_placeholder: &'static str,
        pub watchdog_empty: &'static str,
        pub rule_eco_on: &'static str,
        pub rule_eco_off: &'static str,
        pub group_ignored: &'static str,
        pub ignored_desc: &'static str,
        pub btn_restore_all: &'static str,
        pub btn_restore: &'static str,
        pub group_hotkeys: &'static str,
        pub group_hotkeys_hint: &'static str,
        pub hk_toggle_win_title: &'static str,
        pub hk_toggle_win_desc: &'static str,
        pub hk_toggle_pill_title: &'static str,
        pub hk_toggle_pill_desc: &'static str,
        pub hk_clean_mem_title: &'static str,
        pub hk_clean_mem_desc: &'static str,
        pub hk_hunter_title: &'static str,
        pub hk_hunter_desc: &'static str,
        pub hk_recording: &'static str,
        pub hk_unset: &'static str,
        pub btn_clear: &'static str,
        pub group_window_behavior: &'static str,
        pub row_default_tab_title: &'static str,
        pub row_default_tab_desc: &'static str,
        pub default_tab_proc: &'static str,
        pub default_tab_perf: &'static str,
        pub default_tab_hunter: &'static str,
        pub default_tab_settings: &'static str,
        pub default_tab_kernel: &'static str,
        pub default_tab_svc: &'static str,
        pub default_tab_startup: &'static str,
        pub default_tab_mem: &'static str,
        pub default_tab_users: &'static str,
        pub row_close_behavior_title: &'static str,
        pub row_close_behavior_desc: &'static str,
        pub close_tray: &'static str,
        pub close_exit: &'static str,
        pub close_ask: &'static str,
        pub row_always_on_top_title: &'static str,
        pub row_always_on_top_desc: &'static str,
        pub row_esc_close_title: &'static str,
        pub row_esc_close_desc: &'static str,
        pub row_trim_on_hide_title: &'static str,
        pub row_trim_on_hide_desc: &'static str,
        pub row_hover_pause_title: &'static str,
        pub row_hover_pause_desc: &'static str,
        pub group_system_integration: &'static str,
        pub row_perm_title: &'static str,
        pub perm_current_admin: &'static str,
        pub perm_current_standard: &'static str,
        pub row_default_perm_unsaved: &'static str,
        pub row_default_perm_title: &'static str,
        pub row_default_perm_desc: &'static str,
        pub perm_standard: &'static str,
        pub perm_admin: &'static str,
        pub autostart_foreign: &'static str,
        pub autostart_invalid: &'static str,
        pub autostart_desc: &'static str,
        pub row_autostart_title: &'static str,
        pub autostart_off: &'static str,
        pub autostart_standard: &'static str,
        pub autostart_admin: &'static str,
        pub row_ifeo_title: &'static str,
        pub row_ifeo_desc: &'static str,
        pub row_hw_accel_title: &'static str,
        pub row_hw_accel_desc: &'static str,
        pub group_backup: &'static str,
        pub row_export_import_title: &'static str,
        pub row_export_import_desc: &'static str,
        pub btn_export_json: &'static str,
        pub btn_import_json: &'static str,
        pub row_reset_title: &'static str,
        pub row_reset_desc: &'static str,
        pub last_check_prefix: &'static str,
        pub last_check_never: &'static str,
        pub group_updates: &'static str,
        pub channel_beta: &'static str,
        pub channel_stable: &'static str,
        pub update_idle_desc: &'static str,
        pub update_checking_desc: &'static str,
        pub update_up_to_date_desc: &'static str,
        pub update_found_prefix: &'static str,
        pub update_downloading_prefix: &'static str,
        pub update_ready_prefix: &'static str,
        pub update_ready_suffix: &'static str,
        pub update_failed_prefix: &'static str,
        pub btn_checking: &'static str,
        pub btn_check_update: &'static str,
        pub skipped_prefix: &'static str,
        pub skip_prefix: &'static str,
        pub btn_full_changelog: &'static str,
        pub row_update_strategy_title: &'static str,
        pub row_update_strategy_desc: &'static str,
        pub update_strat_startup: &'static str,
        pub update_strat_auto: &'static str,
        pub update_strat_manual: &'static str,
    }
}

string_group! {
    /// UI strings for the multi-step first-run onboarding wizard.
    pub struct OnboardingStrings {
        pub dialog_name: &'static str,
        pub welcome_badge: &'static str,
        pub step1_title: &'static str,
        pub step1_subtitle: &'static str,
        pub step2_title: &'static str,
        pub step2_subtitle: &'static str,
        pub step3_title: &'static str,
        pub step3_subtitle: &'static str,
        pub row_language_title: &'static str,
        pub row_language_desc: &'static str,
        pub row_theme_title: &'static str,
        pub row_theme_desc: &'static str,
        pub theme_system: &'static str,
        pub theme_light: &'static str,
        pub theme_dark: &'static str,
        pub row_default_perm_title: &'static str,
        pub row_default_perm_desc: &'static str,
        pub row_autostart_title: &'static str,
        pub row_autostart_desc: &'static str,
        pub row_ifeo_title: &'static str,
        pub row_ifeo_desc: &'static str,
        pub row_ifeo_admin_hint: &'static str,
        pub row_floating_pill_title: &'static str,
        pub row_floating_pill_desc: &'static str,
        pub row_taskbar_capsule_title: &'static str,
        pub row_taskbar_capsule_desc: &'static str,
        pub row_refresh_interval_title: &'static str,
        pub row_refresh_interval_desc: &'static str,
        pub btn_skip: &'static str,
        pub btn_back: &'static str,
        pub btn_next: &'static str,
        pub btn_get_started: &'static str,
        pub step_indicator_1: &'static str,
        pub step_indicator_2: &'static str,
        pub step_indicator_3: &'static str,
        pub settings_rerun_title: &'static str,
        pub settings_rerun_desc: &'static str,
        pub settings_rerun_btn: &'static str,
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
