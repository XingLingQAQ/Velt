//! User preferences, missing-field defaults, and JSON persistence.

use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, REG_SZ, REG_VALUE_TYPE,
    RegDeleteValueW, RegQueryValueExW,
};
use windows::core::{PCWSTR, w};

use crate::i18n::Language;
use crate::registry::{self, RegistryKey, decode_string, io_error};
use crate::{CoreError, HotkeyConfig, MemoryCleanTargets};

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const PERSONALIZE_KEY: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
const APPS_USE_LIGHT_THEME_VALUE: PCWSTR = w!("AppsUseLightTheme");
const SYSTEM_USES_LIGHT_THEME_VALUE: PCWSTR = w!("SystemUsesLightTheme");

pub const METRIC_CPU: u8 = 1 << 0;
pub const METRIC_MEM: u8 = 1 << 1;
pub const METRIC_NET: u8 = 1 << 2;
pub const METRIC_GPU: u8 = 1 << 3;
pub const METRIC_DISK: u8 = 1 << 4;
pub const METRIC_NPU: u8 = 1 << 5;
pub const METRIC_TEMP: u8 = 1 << 6;
pub const METRIC_ALL_MASK: u8 =
    METRIC_CPU | METRIC_MEM | METRIC_NET | METRIC_GPU | METRIC_DISK | METRIC_NPU | METRIC_TEMP;
pub const FLOATING_SUPPORTED_METRICS: u8 =
    METRIC_CPU | METRIC_MEM | METRIC_NET | METRIC_GPU | METRIC_NPU | METRIC_TEMP;
pub const TASKBAR_SUPPORTED_METRICS: u8 =
    METRIC_CPU | METRIC_MEM | METRIC_NET | METRIC_GPU | METRIC_DISK;

pub const WIDGET_METRIC_COUNT: usize = 7;
pub const WIDGET_OPACITY_PRESETS: [u8; 4] = [70, 85, 95, 100];

/// Ordering of dual-line upload/download speeds in the floating pill and taskbar widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NetSpeedOrder {
    #[default]
    UploadTop = 0,
    DownloadTop = 1,
}

impl NetSpeedOrder {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::DownloadTop,
            _ => Self::UploadTop,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UploadTop => "upload_top",
            Self::DownloadTop => "download_top",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().trim_matches('"').to_ascii_lowercase().as_str() {
            "download_top" | "down_top" | "1" => Self::DownloadTop,
            _ => Self::UploadTop,
        }
    }
}

/// Visual density preset synchronized across floating pill and taskbar widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WidgetDensity {
    Compact = 0,
    #[default]
    Standard = 1,
    Comfortable = 2,
}

impl WidgetDensity {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Compact,
            2 => Self::Comfortable,
            _ => Self::Standard,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Standard => "standard",
            Self::Comfortable => "comfortable",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().trim_matches('"').to_ascii_lowercase().as_str() {
            "compact" | "0" => Self::Compact,
            "comfortable" | "2" => Self::Comfortable,
            _ => Self::Standard,
        }
    }
}

/// Individual hardware telemetry metric that can be enabled and ordered in monitor widgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum WidgetMetric {
    Cpu = 0,
    Memory = 1,
    Network = 2,
    Gpu = 3,
    Disk = 4,
    Npu = 5,
    Temperature = 6,
}

impl WidgetMetric {
    pub const ALL: [Self; WIDGET_METRIC_COUNT] = [
        Self::Cpu,
        Self::Memory,
        Self::Network,
        Self::Gpu,
        Self::Disk,
        Self::Npu,
        Self::Temperature,
    ];

    pub const fn bit(self) -> u8 {
        match self {
            Self::Cpu => METRIC_CPU,
            Self::Memory => METRIC_MEM,
            Self::Network => METRIC_NET,
            Self::Gpu => METRIC_GPU,
            Self::Disk => METRIC_DISK,
            Self::Npu => METRIC_NPU,
            Self::Temperature => METRIC_TEMP,
        }
    }

    pub const fn from_bit(bit: u8) -> Option<Self> {
        match bit {
            METRIC_CPU => Some(Self::Cpu),
            METRIC_MEM => Some(Self::Memory),
            METRIC_NET => Some(Self::Network),
            METRIC_GPU => Some(Self::Gpu),
            METRIC_DISK => Some(Self::Disk),
            METRIC_NPU => Some(Self::Npu),
            METRIC_TEMP => Some(Self::Temperature),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::Network => "network",
            Self::Gpu => "gpu",
            Self::Disk => "disk",
            Self::Npu => "npu",
            Self::Temperature => "temperature",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().trim_matches('"').to_ascii_lowercase().as_str() {
            "cpu" => Some(Self::Cpu),
            "memory" | "mem" | "ram" => Some(Self::Memory),
            "network" | "net" => Some(Self::Network),
            "gpu" => Some(Self::Gpu),
            "disk" | "dsk" => Some(Self::Disk),
            "npu" => Some(Self::Npu),
            "temperature" | "temp" => Some(Self::Temperature),
            _ => None,
        }
    }
}

/// Fixed-size zero-allocation ordered list of all widget metrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WidgetMetricOrder(pub [WidgetMetric; WIDGET_METRIC_COUNT]);

impl Default for WidgetMetricOrder {
    fn default() -> Self {
        Self(WidgetMetric::ALL)
    }
}

impl WidgetMetricOrder {
    pub const fn as_slice(&self) -> &[WidgetMetric; WIDGET_METRIC_COUNT] {
        &self.0
    }

    /// Deduplicates `input` while preserving order and appends any missing metrics in canonical order.
    pub fn normalize(input: &[WidgetMetric]) -> Self {
        let mut out = WidgetMetric::ALL;
        let mut seen = 0u8;
        let mut len = 0usize;
        for &m in input {
            let bit = m.bit();
            if (seen & bit) == 0 && len < WIDGET_METRIC_COUNT {
                seen |= bit;
                out[len] = m;
                len += 1;
            }
        }
        for m in WidgetMetric::ALL {
            let bit = m.bit();
            if (seen & bit) == 0 && len < WIDGET_METRIC_COUNT {
                seen |= bit;
                out[len] = m;
                len += 1;
            }
        }
        Self(out)
    }

    pub fn index_of(&self, metric: WidgetMetric) -> Option<usize> {
        self.0.iter().position(|&m| m == metric)
    }

    pub fn move_up(&mut self, metric: WidgetMetric) -> bool {
        self.move_up_within(metric, METRIC_ALL_MASK)
    }

    pub fn move_down(&mut self, metric: WidgetMetric) -> bool {
        self.move_down_within(metric, METRIC_ALL_MASK)
    }

    /// Moves `metric` before the nearest preceding metric belonging to `supported_mask`.
    pub fn move_up_within(&mut self, metric: WidgetMetric, supported_mask: u8) -> bool {
        let Some(idx) = self.index_of(metric) else {
            return false;
        };
        let Some(prev) = (0..idx)
            .rev()
            .find(|&i| (self.0[i].bit() & supported_mask) != 0)
        else {
            return false;
        };
        self.0.swap(prev, idx);
        true
    }

    /// Moves `metric` after the nearest following metric belonging to `supported_mask`.
    pub fn move_down_within(&mut self, metric: WidgetMetric, supported_mask: u8) -> bool {
        let Some(idx) = self.index_of(metric) else {
            return false;
        };
        let Some(next) =
            ((idx + 1)..WIDGET_METRIC_COUNT).find(|&i| (self.0[i].bit() & supported_mask) != 0)
        else {
            return false;
        };
        self.0.swap(idx, next);
        true
    }

    pub fn can_move_up_within(&self, metric: WidgetMetric, supported_mask: u8) -> bool {
        let Some(idx) = self.index_of(metric) else {
            return false;
        };
        (0..idx).any(|i| (self.0[i].bit() & supported_mask) != 0)
    }

    pub fn can_move_down_within(&self, metric: WidgetMetric, supported_mask: u8) -> bool {
        let Some(idx) = self.index_of(metric) else {
            return false;
        };
        ((idx + 1)..WIDGET_METRIC_COUNT).any(|i| (self.0[i].bit() & supported_mask) != 0)
    }

    /// Moves `metric` to `target_visible_idx` among the metrics in `supported`,
    /// preserving the array positions and relative order of unsupported metrics.
    pub fn move_to_visible_slot(
        &mut self,
        metric: WidgetMetric,
        target_visible_idx: usize,
        supported: &[WidgetMetric],
    ) -> bool {
        let mut mask = 0u8;
        for &m in supported {
            mask |= m.bit();
        }
        self.move_to_visible_slot_mask(metric, target_visible_idx, mask)
    }

    /// Moves `metric` to `target_visible_idx` among the metrics matching `supported_mask`,
    /// preserving the array positions and relative order of unsupported metrics.
    pub fn move_to_visible_slot_mask(
        &mut self,
        metric: WidgetMetric,
        target_visible_idx: usize,
        supported_mask: u8,
    ) -> bool {
        if (metric.bit() & supported_mask) == 0 {
            return false;
        }
        let mut slots = [0usize; WIDGET_METRIC_COUNT];
        let mut count = 0usize;
        let mut from_vis = None;
        for (i, &m) in self.0.iter().enumerate() {
            if (m.bit() & supported_mask) != 0 {
                if m == metric {
                    from_vis = Some(count);
                }
                slots[count] = i;
                count += 1;
            }
        }
        let Some(from_vis) = from_vis else {
            return false;
        };
        if count <= 1 {
            return false;
        }
        let to_vis = target_visible_idx.min(count - 1);
        if from_vis == to_vis {
            return false;
        }
        if from_vis < to_vis {
            for i in from_vis..to_vis {
                self.0[slots[i]] = self.0[slots[i + 1]];
            }
        } else {
            for i in (to_vis..from_vis).rev() {
                self.0[slots[i + 1]] = self.0[slots[i]];
            }
        }
        self.0[slots[to_vis]] = metric;
        true
    }
}

/// Compact bitmask selecting which performance metrics are shown in a monitor surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorMetrics(pub u8);

impl MonitorMetrics {
    pub const DEFAULT_FLOATING: Self = Self(METRIC_CPU | METRIC_MEM | METRIC_NET | METRIC_GPU);
    pub const DEFAULT_TASKBAR: Self = Self(METRIC_CPU | METRIC_MEM | METRIC_NET);

    pub const fn from_bits(bits: u8) -> Self {
        Self(bits & METRIC_ALL_MASK)
    }

    pub const fn bits(self) -> u8 {
        self.0 & METRIC_ALL_MASK
    }

    pub const fn has(self, bit: u8) -> bool {
        (self.0 & bit) != 0
    }

    pub const fn count_within(self, supported_mask: u8) -> u32 {
        (self.0 & supported_mask).count_ones()
    }

    pub fn toggle(&mut self, bit: u8) {
        self.0 = (self.0 ^ bit) & METRIC_ALL_MASK;
    }

    /// Toggles `bit` while enforcing that at least 1 metric in `supported_mask` remains enabled.
    pub fn toggle_non_empty(&mut self, bit: u8, supported_mask: u8) -> bool {
        let bit = bit & METRIC_ALL_MASK;
        if bit == 0 {
            return false;
        }
        if self.has(bit) && self.count_within(supported_mask) <= 1 {
            return false;
        }
        self.0 = (self.0 ^ bit) & METRIC_ALL_MASK;
        true
    }

    /// Ensures at least one metric within `supported_mask` is enabled, falling back to `fallback`.
    pub const fn ensure_non_empty(self, supported_mask: u8, fallback: Self) -> Self {
        if self.count_within(supported_mask) == 0 {
            fallback
        } else {
            self
        }
    }
}

pub const EXTRA_COL_RUNTIME: u32 = 1 << 0;
pub const EXTRA_COL_KERNEL_USER_CPU: u32 = 1 << 1;
pub const EXTRA_COL_CONTEXT_SWITCHES: u32 = 1 << 2;
pub const EXTRA_COL_HARD_FAULTS: u32 = 1 << 3;
pub const EXTRA_COL_PAGED_POOL: u32 = 1 << 4;
pub const EXTRA_COL_NON_PAGED_POOL: u32 = 1 << 5;
pub const EXTRA_COL_GPU_DEDICATED: u32 = 1 << 6;
pub const EXTRA_COL_GPU_SHARED: u32 = 1 << 7;
pub const EXTRA_COL_COMMAND_LINE: u32 = 1 << 8;
pub const EXTRA_COL_ARCH: u32 = 1 << 9;
pub const EXTRA_COL_ELEVATED: u32 = 1 << 10;
pub const EXTRA_COL_FILE_VERSION: u32 = 1 << 11;
pub const EXTRA_COL_POWER_USAGE: u32 = 1 << 12;
pub const EXTRA_COL_ALL_MASK: u32 = (1 << 13) - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ByteUnit {
    #[default]
    Legacy,
    BinaryIec,
    DecimalSi,
}

impl ByteUnit {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Legacy => "legacy",
            Self::BinaryIec => "iec",
            Self::DecimalSi => "si",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().trim_matches('"').to_ascii_lowercase().as_str() {
            "iec" | "binary" | "binary_iec" => Self::BinaryIec,
            "si" | "decimal" | "decimal_si" => Self::DecimalSi,
            _ => Self::Legacy,
        }
    }

    pub fn base(self) -> f64 {
        match self {
            Self::Legacy | Self::BinaryIec => 1024.0,
            Self::DecimalSi => 1000.0,
        }
    }

    pub fn size_units(self) -> [&'static str; 5] {
        match self {
            Self::Legacy => ["B", "KB", "MB", "GB", "TB"],
            Self::BinaryIec => ["B", "KiB", "MiB", "GiB", "TiB"],
            Self::DecimalSi => ["B", "kB", "MB", "GB", "TB"],
        }
    }

    pub fn rate_units(self) -> [&'static str; 4] {
        match self {
            Self::Legacy => ["B/s", "KB/s", "MB/s", "GB/s"],
            Self::BinaryIec => ["B/s", "KiB/s", "MiB/s", "GiB/s"],
            Self::DecimalSi => ["B/s", "kB/s", "MB/s", "GB/s"],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrayIconStyle {
    #[default]
    AppIcon = 0,
    Sparkline = 1,
    Bar = 2,
    Number = 3,
}

impl TrayIconStyle {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Sparkline,
            2 => Self::Bar,
            3 => Self::Number,
            _ => Self::AppIcon,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AppIcon => "app_icon",
            Self::Sparkline => "sparkline",
            Self::Bar => "bar",
            Self::Number => "number",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().trim_matches('"').to_ascii_lowercase().as_str() {
            "sparkline" => Self::Sparkline,
            "bar" | "1" => Self::Bar,
            "number" | "2" | "3" => Self::Number,
            _ => Self::AppIcon,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PillSurface {
    #[default]
    FollowTheme = 0,
    Frosted = 1,
    CarbonDark = 2,
}

impl PillSurface {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Frosted,
            2 => Self::CarbonDark,
            _ => Self::FollowTheme,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FollowTheme => "follow_theme",
            Self::Frosted => "frosted",
            Self::CarbonDark => "carbon_dark",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().trim_matches('"').to_ascii_lowercase().as_str() {
            "frosted" | "1" => Self::Frosted,
            "carbon_dark" | "carbon" | "2" => Self::CarbonDark,
            _ => Self::FollowTheme,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PillDoubleClickAction {
    #[default]
    OpenMain = 0,
    CleanMemory = 1,
    CycleStyle = 2,
}

impl PillDoubleClickAction {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::CleanMemory,
            2 => Self::CycleStyle,
            _ => Self::OpenMain,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OpenMain => "open_main",
            Self::CleanMemory => "clean_memory",
            Self::CycleStyle => "cycle_style",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().trim_matches('"').to_ascii_lowercase().as_str() {
            "clean_memory" | "clean" | "1" => Self::CleanMemory,
            "cycle_style" | "style" | "2" => Self::CycleStyle,
            _ => Self::OpenMain,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TaskbarLayoutMode {
    #[default]
    CompactSingle = 0,
    DualRow = 1,
    SplitDual = 2,
}

impl TaskbarLayoutMode {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::DualRow,
            2 => Self::SplitDual,
            _ => Self::CompactSingle,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CompactSingle => "compact_single",
            Self::DualRow => "dual_row",
            Self::SplitDual => "split_dual",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().trim_matches('"').to_ascii_lowercase().as_str() {
            "dual_row" | "1" => Self::DualRow,
            "split_dual" | "2" => Self::SplitDual,
            _ => Self::CompactSingle,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TaskbarDockSide {
    #[default]
    Left,
    Center,
    Right,
}

impl TaskbarDockSide {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().trim_matches('"').to_ascii_lowercase().as_str() {
            "center" => Self::Center,
            "right" => Self::Right,
            _ => Self::Left,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CloseBehavior {
    #[default]
    Ask,
    MinimizeToTray,
    Exit,
}

impl CloseBehavior {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::MinimizeToTray => "minimize_to_tray",
            Self::Exit => "exit",
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        match token.trim().trim_matches('"') {
            "ask" => Some(Self::Ask),
            "minimize_to_tray" => Some(Self::MinimizeToTray),
            "exit" => Some(Self::Exit),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdatePolicy {
    #[default]
    Notify,
    Auto,
    Manual,
}

impl UpdatePolicy {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Notify => "notify",
            Self::Auto => "auto",
            Self::Manual => "manual",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VeltSettings {
    pub auto_clean_mem_threshold: Option<u8>,
    pub auto_clean_interval_mins: Option<u16>,
    pub mem_clean_targets: MemoryCleanTargets,
    pub floating_pill_enabled: bool,
    pub floating_pill_metrics: MonitorMetrics,
    pub floating_pill_locked: bool,
    pub floating_pill_pos: Option<(i32, i32)>,
    pub floating_pill_style: u8,
    pub floating_pill_surface: PillSurface,
    pub floating_pill_opacity: u8,
    pub floating_pill_show_bars: bool,
    pub floating_pill_dblclick: PillDoubleClickAction,
    pub floating_pill_snap_edge: bool,
    pub floating_pill_auto_hide_fullscreen: bool,
    pub pill_click_through: bool,
    pub taskbar_display_enabled: bool,
    pub taskbar_display_metrics: MonitorMetrics,
    pub taskbar_layout_mode: TaskbarLayoutMode,
    pub taskbar_display_side: TaskbarDockSide,
    pub taskbar_show_tray_preview: bool,
    pub taskbar_display_auto_hide_fullscreen: bool,
    pub taskbar_font_scale_pct: u8,
    pub widget_net_speed_order: NetSpeedOrder,
    pub widget_metric_order: WidgetMetricOrder,
    pub widget_density: WidgetDensity,
    pub widget_show_labels: bool,
    pub launch_at_startup: bool,
    pub close_behavior: CloseBehavior,
    pub esc_closes_window: bool,
    pub toggle_window_hotkey: Option<HotkeyConfig>,
    pub toggle_pill_hotkey: Option<HotkeyConfig>,
    pub memory_clean_hotkey: Option<HotkeyConfig>,
    pub hunter_hotkey: Option<HotkeyConfig>,
    pub always_on_top: bool,
    /// Only a normal interactive cold start may request the Windows elevation prompt.
    pub default_run_as_admin: bool,
    pub default_tab: u8,
    pub tray_icon_style: TrayIconStyle,
    pub theme_dark: bool,
    pub theme_follow_system: bool,
    pub accent_color: u8,
    pub custom_accent_hex: Option<u32>,
    pub row_density: u8,
    pub font_scale_pct: u8,
    pub sample_interval_ms: u64,
    pub cpu_alert_threshold: u8,
    pub mem_alert_threshold: u8,
    pub fullscreen_throttle_sampling: bool,
    pub fullscreen_silence_alerts: bool,
    pub auto_check_update: bool,
    pub auto_update: bool,
    pub skipped_version: Option<String>,
    pub last_update_check: Option<u64>,
    pub selected_net_adapter_luid: Option<u64>,
    pub cpu_use_utility: bool,
    pub leak_detection_enabled: bool,
    pub leak_ignored_processes: Vec<String>,
    pub hover_pause_sort: bool,
    pub proc_col_status: bool,
    pub proc_col_gpu: bool,
    pub proc_col_disk: bool,
    pub proc_col_net: bool,
    pub proc_col_threads: bool,
    pub proc_extra_cols: u32,
    pub byte_unit: ByteUnit,
    pub trim_on_tray_hide: bool,
    pub hardware_acceleration: bool,
    pub language: Language,
    pub onboarding_completed: bool,
}

impl Default for VeltSettings {
    fn default() -> Self {
        Self {
            auto_clean_mem_threshold: None,
            auto_clean_interval_mins: None,
            mem_clean_targets: MemoryCleanTargets::gentle(),
            floating_pill_enabled: false,
            floating_pill_metrics: MonitorMetrics::DEFAULT_FLOATING,
            floating_pill_locked: false,
            floating_pill_pos: None,
            floating_pill_style: 0,
            floating_pill_surface: PillSurface::FollowTheme,
            floating_pill_opacity: 100,
            floating_pill_show_bars: true,
            floating_pill_dblclick: PillDoubleClickAction::OpenMain,
            floating_pill_snap_edge: true,
            floating_pill_auto_hide_fullscreen: true,
            pill_click_through: false,
            taskbar_display_enabled: false,
            taskbar_display_metrics: MonitorMetrics::DEFAULT_TASKBAR,
            taskbar_layout_mode: TaskbarLayoutMode::CompactSingle,
            taskbar_display_side: TaskbarDockSide::Left,
            taskbar_show_tray_preview: true,
            taskbar_display_auto_hide_fullscreen: true,
            taskbar_font_scale_pct: 100,
            widget_net_speed_order: NetSpeedOrder::UploadTop,
            widget_metric_order: WidgetMetricOrder::default(),
            widget_density: WidgetDensity::Standard,
            widget_show_labels: true,
            launch_at_startup: false,
            close_behavior: CloseBehavior::Ask,
            esc_closes_window: true,
            toggle_window_hotkey: None,
            toggle_pill_hotkey: None,
            memory_clean_hotkey: None,
            hunter_hotkey: None,
            always_on_top: false,
            default_run_as_admin: false,
            default_tab: 0,
            tray_icon_style: TrayIconStyle::Sparkline,
            theme_dark: false,
            theme_follow_system: false,
            accent_color: 0,
            custom_accent_hex: None,
            row_density: 1,
            font_scale_pct: 100,
            sample_interval_ms: 1000,
            cpu_alert_threshold: 85,
            mem_alert_threshold: 85,
            fullscreen_throttle_sampling: true,
            fullscreen_silence_alerts: true,
            auto_check_update: true,
            auto_update: false,
            skipped_version: None,
            last_update_check: None,
            selected_net_adapter_luid: None,
            cpu_use_utility: false,
            leak_detection_enabled: true,
            leak_ignored_processes: Vec::new(),
            hover_pause_sort: true,
            proc_col_status: true,
            proc_col_gpu: true,
            proc_col_disk: true,
            proc_col_net: true,
            proc_col_threads: false,
            proc_extra_cols: 0,
            byte_unit: ByteUnit::Legacy,
            trim_on_tray_hide: true,
            hardware_acceleration: true,
            language: Language::Auto,
            onboarding_completed: false,
        }
    }
}

impl VeltSettings {
    pub fn reset_proc_columns(&mut self) {
        let defaults = Self::default();
        self.proc_col_status = defaults.proc_col_status;
        self.proc_col_gpu = defaults.proc_col_gpu;
        self.proc_col_disk = defaults.proc_col_disk;
        self.proc_col_net = defaults.proc_col_net;
        self.proc_col_threads = defaults.proc_col_threads;
        self.proc_extra_cols = defaults.proc_extra_cols;
    }

    pub const fn effective_update_policy(&self) -> UpdatePolicy {
        if self.auto_update {
            UpdatePolicy::Auto
        } else if self.auto_check_update {
            UpdatePolicy::Notify
        } else {
            UpdatePolicy::Manual
        }
    }

    pub fn set_update_policy(&mut self, policy: UpdatePolicy) {
        match policy {
            UpdatePolicy::Notify => {
                self.auto_check_update = true;
                self.auto_update = false;
            }
            UpdatePolicy::Auto => {
                self.auto_check_update = true;
                self.auto_update = true;
            }
            UpdatePolicy::Manual => {
                self.auto_check_update = false;
                self.auto_update = false;
            }
        }
    }
}

pub(crate) fn migrate_legacy_data_dir(velt_dir: &std::path::Path, legacy_dir: &std::path::Path) {
    if velt_dir.exists() || !legacy_dir.is_dir() {
        return;
    }
    if std::fs::rename(legacy_dir, velt_dir).is_ok() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(legacy_dir) else {
        return;
    };
    let files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    if files.is_empty() {
        return;
    }
    if std::fs::create_dir_all(velt_dir).is_err() {
        return;
    }
    let mut copied_any = false;
    for src in files {
        if let Some(name) = src.file_name()
            && std::fs::copy(&src, velt_dir.join(name)).is_ok()
        {
            copied_any = true;
        }
    }
    if !copied_any {
        let _ = std::fs::remove_dir(velt_dir);
    }
}

pub fn app_data_dir() -> Option<PathBuf> {
    let dir = std::env::var_os("APPDATA")?;
    let velt_dir = PathBuf::from(&dir).join("Velt");
    let legacy_dir = PathBuf::from(&dir).join("Pulse");
    migrate_legacy_data_dir(&velt_dir, &legacy_dir);
    Some(velt_dir)
}

pub fn settings_file_path() -> Option<PathBuf> {
    app_data_dir().map(|dir| dir.join("settings.json"))
}

fn startup_command_matches(command: &str, exe: &std::path::Path) -> bool {
    let path = exe.to_string_lossy();
    let command = command.trim();
    if command.eq_ignore_ascii_case(path.as_ref()) {
        return true;
    }
    let Some(rest) = command.strip_prefix('"') else {
        return false;
    };
    let Some(after_path) = rest
        .get(..path.len())
        .filter(|p| p.eq_ignore_ascii_case(path.as_ref()))
        .and_then(|_| rest.get(path.len()..))
        .and_then(|s| s.strip_prefix('"'))
    else {
        return false;
    };
    after_path.is_empty()
        || after_path.eq_ignore_ascii_case(" --minimized")
        || after_path.eq_ignore_ascii_case(" --no-elevate")
        || after_path.eq_ignore_ascii_case(" --no-elevate --minimized")
}

fn startup_command_is_current(command: &str, exe: &std::path::Path) -> bool {
    let path = exe.to_string_lossy();
    let command = command.trim();
    let Some(rest) = command.strip_prefix('"') else {
        return false;
    };
    rest.get(..path.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(path.as_ref()))
        && rest
            .get(path.len()..)
            .is_some_and(|s| s.eq_ignore_ascii_case("\" --no-elevate --minimized"))
}

fn needs_run_at_startup_sync(value_name: &str, command: &str, exe: &std::path::Path) -> bool {
    startup_command_matches(command, exe)
        && (value_name != "Velt" || !startup_command_is_current(command, exe))
}

/// Migrates legacy `Run` autostart entries for this executable so logon starts minimized.
pub fn sync_run_at_startup_if_needed() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Ok(Some(key)) = RegistryKey::open(HKEY_CURRENT_USER, RUN_KEY, KEY_QUERY_VALUE) else {
        return;
    };
    for value_name in ["Velt", "Pulse"] {
        if let Ok(Some((REG_SZ, data))) = key.value(value_name)
            && needs_run_at_startup_sync(value_name, &decode_string(&data), &exe)
        {
            let _ = set_run_at_startup(true);
            return;
        }
    }
}

fn unmarked_login_command(command: &str, exe: &std::path::Path) -> bool {
    let command = command.trim();
    let path = command
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(command);
    path.eq_ignore_ascii_case(&exe.to_string_lossy())
}

/// Old unmarked login commands are indistinguishable from a manual launch.
/// Fail closed until the normal startup migration has stamped the Run entry.
pub fn has_unmarked_login_command() -> Result<bool, CoreError> {
    let exe = std::env::current_exe().map_err(io_error)?;
    let Some(key) = RegistryKey::open(HKEY_CURRENT_USER, RUN_KEY, KEY_QUERY_VALUE)? else {
        return Ok(false);
    };
    for value_name in ["Velt", "Pulse"] {
        if let Some((REG_SZ, data)) = key.value(value_name)? {
            let command = decode_string(&data);
            if unmarked_login_command(&command, &exe) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Missing entries are off; registry and executable-path failures remain errors.
pub fn is_run_at_startup() -> Result<bool, CoreError> {
    let exe = std::env::current_exe().map_err(io_error)?;
    let Some(key) = RegistryKey::open(HKEY_CURRENT_USER, RUN_KEY, KEY_QUERY_VALUE)? else {
        return Ok(false);
    };
    for value_name in ["Velt", "Pulse"] {
        if let Some((REG_SZ, data)) = key.value(value_name)?
            && startup_command_matches(&decode_string(&data), &exe)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn set_run_at_startup(enable: bool) -> Result<(), CoreError> {
    let exe = std::env::current_exe().map_err(io_error)?;
    if enable {
        let data: Vec<u8> = [b'"' as u16]
            .into_iter()
            .chain(exe.as_os_str().encode_wide())
            .chain("\" --no-elevate --minimized".encode_utf16())
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        let key = RegistryKey::create(HKEY_CURRENT_USER, RUN_KEY)?;
        if let Some((kind, value)) = key.value("Velt")?
            && (kind != REG_SZ || !startup_command_matches(&decode_string(&value), &exe))
        {
            return Err(CoreError::Win32(
                windows::Win32::Foundation::ERROR_ALREADY_EXISTS.0,
            ));
        }
        remove_owned_startup_value(&key, "Pulse", &exe)?;
        return key.set_value("Velt", REG_SZ, &data);
    }
    let Some(key) = RegistryKey::open(HKEY_CURRENT_USER, RUN_KEY, KEY_QUERY_VALUE | KEY_SET_VALUE)?
    else {
        return Ok(());
    };
    remove_owned_startup_value(&key, "Pulse", &exe)?;
    remove_owned_startup_value(&key, "Velt", &exe)
}

fn remove_owned_startup_value(
    key: &RegistryKey,
    name: &str,
    exe: &std::path::Path,
) -> Result<(), CoreError> {
    let Some((kind, value)) = key.value(name)? else {
        return Ok(());
    };
    if kind != REG_SZ || !startup_command_matches(&decode_string(&value), exe) {
        return Ok(());
    }
    let name = crate::to_wide_null(name);
    // SAFETY: The same queried key has set-value access; name is NUL-terminated and live.
    let status = unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) };
    if registry::is_missing(status) {
        Ok(())
    } else {
        status.ok().map_err(|_| registry::error(status))
    }
}

pub fn serialize_settings_json(s: &VeltSettings) -> String {
    serialize_settings(s)
}

pub fn parse_settings_json(content: &str) -> Option<VeltSettings> {
    let trimmed = content.trim();
    if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
        return None;
    }
    Some(parse_settings(trimmed))
}

pub(crate) fn serialize_settings(s: &VeltSettings) -> String {
    use std::fmt::Write as _;
    enum Val<'a> {
        Bool(bool),
        U64(u64),
        OptU64(Option<u64>),
        OptI32(Option<i32>),
        Str(&'a str),
        OptStr(Option<&'a str>),
    }
    let t = s.mem_clean_targets;
    let fields: [(&str, Val<'_>); 72] = [
        (
            "auto_clean_mem_threshold",
            Val::OptU64(s.auto_clean_mem_threshold.map(u64::from)),
        ),
        (
            "auto_clean_interval_mins",
            Val::OptU64(s.auto_clean_interval_mins.map(u64::from)),
        ),
        ("mem_target_working_sets", Val::Bool(t.working_sets)),
        ("mem_target_low_standby", Val::Bool(t.low_priority_standby)),
        ("mem_target_full_standby", Val::Bool(t.standby_list)),
        ("mem_target_combine", Val::Bool(t.combine_pages)),
        ("mem_target_file_cache", Val::Bool(t.system_file_cache)),
        ("mem_target_modified", Val::Bool(t.modified_page_list)),
        ("floating_pill_enabled", Val::Bool(s.floating_pill_enabled)),
        (
            "floating_pill_metrics",
            Val::U64(s.floating_pill_metrics.bits() as u64),
        ),
        ("floating_pill_locked", Val::Bool(s.floating_pill_locked)),
        (
            "floating_pill_x",
            Val::OptI32(s.floating_pill_pos.map(|(x, _)| x)),
        ),
        (
            "floating_pill_y",
            Val::OptI32(s.floating_pill_pos.map(|(_, y)| y)),
        ),
        (
            "floating_pill_style",
            Val::U64(s.floating_pill_style as u64),
        ),
        (
            "floating_pill_surface",
            Val::Str(s.floating_pill_surface.as_str()),
        ),
        (
            "floating_pill_opacity",
            Val::U64(s.floating_pill_opacity as u64),
        ),
        (
            "floating_pill_show_bars",
            Val::Bool(s.floating_pill_show_bars),
        ),
        (
            "floating_pill_dblclick",
            Val::Str(s.floating_pill_dblclick.as_str()),
        ),
        (
            "floating_pill_snap_edge",
            Val::Bool(s.floating_pill_snap_edge),
        ),
        (
            "floating_pill_auto_hide_fullscreen",
            Val::Bool(s.floating_pill_auto_hide_fullscreen),
        ),
        ("pill_click_through", Val::Bool(s.pill_click_through)),
        (
            "taskbar_display_enabled",
            Val::Bool(s.taskbar_display_enabled),
        ),
        (
            "taskbar_display_metrics",
            Val::U64(s.taskbar_display_metrics.bits() as u64),
        ),
        (
            "taskbar_layout_mode",
            Val::Str(s.taskbar_layout_mode.as_str()),
        ),
        (
            "taskbar_display_side",
            Val::Str(s.taskbar_display_side.as_str()),
        ),
        (
            "taskbar_show_tray_preview",
            Val::Bool(s.taskbar_show_tray_preview),
        ),
        (
            "taskbar_display_auto_hide_fullscreen",
            Val::Bool(s.taskbar_display_auto_hide_fullscreen),
        ),
        (
            "taskbar_font_scale_pct",
            Val::U64(s.taskbar_font_scale_pct as u64),
        ),
        (
            "widget_net_speed_order",
            Val::Str(s.widget_net_speed_order.as_str()),
        ),
        ("widget_density", Val::Str(s.widget_density.as_str())),
        ("widget_show_labels", Val::Bool(s.widget_show_labels)),
        ("launch_at_startup", Val::Bool(s.launch_at_startup)),
        ("close_behavior", Val::Str(s.close_behavior.as_str())),
        ("esc_closes_window", Val::Bool(s.esc_closes_window)),
        (
            "toggle_window_hotkey",
            Val::OptU64(s.toggle_window_hotkey.map(|h| u64::from(h.encode()))),
        ),
        (
            "toggle_pill_hotkey",
            Val::OptU64(s.toggle_pill_hotkey.map(|h| u64::from(h.encode()))),
        ),
        (
            "memory_clean_hotkey",
            Val::OptU64(s.memory_clean_hotkey.map(|h| u64::from(h.encode()))),
        ),
        (
            "hunter_hotkey",
            Val::OptU64(s.hunter_hotkey.map(|h| u64::from(h.encode()))),
        ),
        ("always_on_top", Val::Bool(s.always_on_top)),
        ("default_run_as_admin", Val::Bool(s.default_run_as_admin)),
        ("default_tab", Val::U64(s.default_tab as u64)),
        ("tray_icon_style", Val::Str(s.tray_icon_style.as_str())),
        ("theme_dark", Val::Bool(s.theme_dark)),
        ("theme_follow_system", Val::Bool(s.theme_follow_system)),
        ("accent_color", Val::U64(s.accent_color as u64)),
        (
            "custom_accent_hex",
            Val::OptU64(s.custom_accent_hex.map(u64::from)),
        ),
        ("row_density", Val::U64(s.row_density as u64)),
        ("font_scale_pct", Val::U64(s.font_scale_pct as u64)),
        ("sample_interval_ms", Val::U64(s.sample_interval_ms)),
        (
            "cpu_alert_threshold",
            Val::U64(s.cpu_alert_threshold as u64),
        ),
        (
            "mem_alert_threshold",
            Val::U64(s.mem_alert_threshold as u64),
        ),
        (
            "fullscreen_throttle_sampling",
            Val::Bool(s.fullscreen_throttle_sampling),
        ),
        (
            "fullscreen_silence_alerts",
            Val::Bool(s.fullscreen_silence_alerts),
        ),
        ("auto_check_update", Val::Bool(s.auto_check_update)),
        ("auto_update", Val::Bool(s.auto_update)),
        ("skipped_version", Val::OptStr(s.skipped_version.as_deref())),
        ("last_update_check", Val::OptU64(s.last_update_check)),
        (
            "selected_net_adapter_luid",
            Val::OptU64(s.selected_net_adapter_luid),
        ),
        ("cpu_use_utility", Val::Bool(s.cpu_use_utility)),
        (
            "leak_detection_enabled",
            Val::Bool(s.leak_detection_enabled),
        ),
        ("hover_pause_sort", Val::Bool(s.hover_pause_sort)),
        ("proc_col_status", Val::Bool(s.proc_col_status)),
        ("proc_col_gpu", Val::Bool(s.proc_col_gpu)),
        ("proc_col_disk", Val::Bool(s.proc_col_disk)),
        ("proc_col_net", Val::Bool(s.proc_col_net)),
        ("proc_col_threads", Val::Bool(s.proc_col_threads)),
        (
            "proc_extra_cols",
            Val::U64((s.proc_extra_cols & EXTRA_COL_ALL_MASK) as u64),
        ),
        ("byte_unit", Val::Str(s.byte_unit.as_str())),
        ("trim_on_tray_hide", Val::Bool(s.trim_on_tray_hide)),
        ("hardware_acceleration", Val::Bool(s.hardware_acceleration)),
        ("language", Val::Str(s.language.as_str())),
        ("onboarding_completed", Val::Bool(s.onboarding_completed)),
    ];
    let mut out = String::with_capacity(1536);
    out.push_str("{\n");
    for (k, v) in fields {
        out.push_str("  \"");
        out.push_str(k);
        out.push_str("\": ");
        match v {
            Val::Bool(b) => out.push_str(if b { "true" } else { "false" }),
            Val::U64(n) => {
                let _ = write!(out, "{n}");
            }
            Val::OptU64(Some(n)) => {
                let _ = write!(out, "{n}");
            }
            Val::OptI32(Some(n)) => {
                let _ = write!(out, "{n}");
            }
            Val::OptU64(None) | Val::OptI32(None) | Val::OptStr(None) => out.push_str("null"),
            Val::Str(sv) | Val::OptStr(Some(sv)) => {
                write_json_escaped_str(&mut out, sv);
            }
        }
        out.push_str(",\n");
    }
    out.push_str("  \"widget_metric_order\": [");
    for (idx, metric) in s.widget_metric_order.as_slice().iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        write_json_escaped_str(&mut out, metric.as_str());
    }
    out.push_str("],\n");
    out.push_str("  \"leak_ignored_processes\": ");
    out.push_str(&serialize_string_array(&s.leak_ignored_processes));
    out.push_str("\n}\n");
    out
}

fn write_json_escaped_str(out: &mut String, value: &str) {
    use std::fmt::Write as _;
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn serialize_string_array(items: &[String]) -> String {
    let mut out = String::from("[");
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        write_json_escaped_str(&mut out, item);
    }
    out.push(']');
    out
}

/// Validates that `content` is a syntactically valid JSON object with no trailing garbage.
fn validate_json_object(content: &str) -> bool {
    fn ws(s: &str) -> &str {
        s.trim_start_matches([' ', '\r', '\n', '\t'])
    }
    fn parse_str(s: &str) -> Option<&str> {
        let s = s.strip_prefix('"')?;
        let mut chars = s.char_indices();
        while let Some((end, c)) = chars.next() {
            match c {
                '"' => return Some(ws(&s[end + 1..])),
                '\\' => match chars.next()?.1 {
                    '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't' => {}
                    'u' => {
                        let mut code = 0u32;
                        for _ in 0..4 {
                            code = code * 16 + chars.next()?.1.to_digit(16)?;
                        }
                        if (0xD800..=0xDBFF).contains(&code) {
                            if chars.next()?.1 != '\\' || chars.next()?.1 != 'u' {
                                return None;
                            }
                            let mut low = 0u32;
                            for _ in 0..4 {
                                low = low * 16 + chars.next()?.1.to_digit(16)?;
                            }
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return None;
                            }
                            let scalar = 0x1_0000 + (((code - 0xD800) << 10) | (low - 0xDC00));
                            char::from_u32(scalar)?;
                        } else if (0xDC00..=0xDFFF).contains(&code) {
                            return None;
                        } else {
                            char::from_u32(code)?;
                        }
                    }
                    _ => return None,
                },
                '\0'..='\u{1f}' => return None,
                _ => {}
            }
        }
        None
    }
    fn parse_value(s: &str, depth: usize) -> Option<&str> {
        if depth > 64 {
            return None;
        }
        let s = ws(s);
        if s.starts_with('"') {
            parse_str(s)
        } else if s.starts_with('{') {
            parse_obj(s, depth + 1)
        } else if let Some(rest) = s.strip_prefix('[') {
            let mut rest = ws(rest);
            if let Some(after) = rest.strip_prefix(']') {
                return Some(ws(after));
            }
            loop {
                rest = parse_value(rest, depth + 1)?;
                if let Some(after) = rest.strip_prefix(',') {
                    rest = ws(after);
                } else {
                    return Some(ws(rest.strip_prefix(']')?));
                }
            }
        } else if let Some(after) = s.strip_prefix("true") {
            Some(ws(after))
        } else if let Some(after) = s.strip_prefix("false") {
            Some(ws(after))
        } else if let Some(after) = s.strip_prefix("null") {
            Some(ws(after))
        } else {
            let bytes = s.as_bytes();
            let mut i = 0;
            if bytes.get(i) == Some(&b'-') {
                i += 1;
            }
            let int_start = i;
            if bytes.get(i) == Some(&b'0') {
                i += 1;
            } else if bytes.get(i).is_some_and(u8::is_ascii_digit) {
                while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                }
            } else {
                return None;
            }
            if i == int_start {
                return None;
            }
            if bytes.get(i) == Some(&b'.') {
                i += 1;
                let frac_start = i;
                while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                }
                if i == frac_start {
                    return None;
                }
            }
            if matches!(bytes.get(i), Some(b'e' | b'E')) {
                i += 1;
                if matches!(bytes.get(i), Some(b'+' | b'-')) {
                    i += 1;
                }
                let exp_start = i;
                while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                }
                if i == exp_start {
                    return None;
                }
            }
            Some(ws(&s[i..]))
        }
    }
    fn parse_obj(s: &str, depth: usize) -> Option<&str> {
        let mut rest = ws(s.strip_prefix('{')?);
        if let Some(after) = rest.strip_prefix('}') {
            return Some(ws(after));
        }
        loop {
            rest = parse_str(rest)?;
            rest = ws(rest.strip_prefix(':')?);
            rest = parse_value(rest, depth)?;
            if let Some(after) = rest.strip_prefix(',') {
                rest = ws(after);
            } else {
                return Some(ws(rest.strip_prefix('}')?));
            }
        }
    }
    parse_obj(ws(content), 0).is_some_and(|rest| ws(rest).is_empty())
}

fn find_json_value_start<'a>(content: &'a str, key: &str) -> Option<&'a str> {
    let key_bytes = key.as_bytes();
    let bytes = content.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    let mut escaped = false;
    let mut depth: usize = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'{' | b'[' => {
                depth += 1;
                i += 1;
                continue;
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
                continue;
            }
            b'"' => {
                // Only match keys at the top-level JSON object (depth == 1).
                if depth == 1 {
                    let key_start = i + 1;
                    let key_end = key_start + key_bytes.len();
                    if key_end < bytes.len()
                        && &bytes[key_start..key_end] == key_bytes
                        && bytes[key_end] == b'"'
                    {
                        let mut j = key_end + 1;
                        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                            j += 1;
                        }
                        if j < bytes.len() && bytes[j] == b':' {
                            return Some(content[j + 1..].trim_start());
                        }
                    }
                }
                in_str = true;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn parse_string_array(content: &str, key: &str) -> Option<Vec<String>> {
    let rest = find_json_value_start(content, key)?;
    if !rest.starts_with('[') {
        return None;
    }
    let mut out = Vec::new();
    let mut in_str = false;
    let mut escaped = false;
    let mut cur = String::new();
    for ch in rest[1..].chars() {
        if in_str {
            if escaped {
                let mapped = match ch {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    other => other,
                };
                cur.push(mapped);
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
                let trimmed = cur.trim();
                if !trimmed.is_empty() {
                    out.push(trimmed.to_owned());
                }
                cur.clear();
            } else {
                cur.push(ch);
            }
        } else if ch == '"' {
            in_str = true;
        } else if ch == ']' {
            return Some(out);
        }
    }
    None
}

fn extract_token<'a>(content: &'a str, key: &str) -> Option<&'a str> {
    let rest = find_json_value_start(content, key)?;
    let end = rest.find([',', '}', '\n', '\r']).unwrap_or(rest.len());
    Some(rest[..end].trim())
}

fn extract_bool(content: &str, key: &str, default: bool) -> bool {
    match extract_token(content, key) {
        Some("true") => true,
        Some("false") => false,
        _ => default,
    }
}

fn extract_u64(content: &str, key: &str) -> Option<u64> {
    extract_token(content, key)?.parse::<u64>().ok()
}

fn extract_json_string(content: &str, key: &str) -> Option<String> {
    let rest = find_json_value_start(content, key)?;
    let after_quote = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = after_quote.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'b' => out.push('\u{0008}'),
                'f' => out.push('\u{000C}'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    if hex.len() != 4 {
                        return None;
                    }
                    let code = u32::from_str_radix(&hex, 16).ok()?;
                    out.push(char::from_u32(code)?);
                }
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

/// Older settings fields intentionally accept partial JSON. A consent-bearing
/// field must not inherit that leniency. Recognize only the flat file format
/// written above (scalars and arrays of strings), with one literal true at
/// the top level. Invalid input still leaves the legacy fields recoverable.
fn explicit_admin_default(content: &str) -> Option<bool> {
    const KEY: &str = "default_run_as_admin";
    if !content.contains(KEY) {
        return Some(false);
    }
    fn ws(s: &str) -> &str {
        s.trim_start_matches([' ', '\r', '\n', '\t'])
    }
    fn string(s: &str) -> Option<(&str, &str)> {
        let s = s.strip_prefix('"')?;
        let mut chars = s.char_indices();
        while let Some((end, c)) = chars.next() {
            match c {
                '"' => return Some((&s[..end], ws(&s[end + 1..]))),
                '\\' => match chars.next()?.1 {
                    '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't' => {}
                    'u' => {
                        let mut code = 0;
                        for _ in 0..4 {
                            code = code * 16 + chars.next()?.1.to_digit(16)?;
                        }
                        char::from_u32(code)?;
                    }
                    _ => return None,
                },
                '\0'..='\u{1f}' => return None,
                _ => {}
            }
        }
        None
    }
    fn value(s: &str) -> Option<&str> {
        if s.starts_with('"') {
            return Some(string(s)?.1);
        }
        if let Some(array) = s.strip_prefix('[') {
            let mut rest = ws(array);
            if !rest.starts_with(']') {
                loop {
                    rest = string(rest)?.1;
                    let Some(next) = rest.strip_prefix(',') else {
                        break;
                    };
                    rest = ws(next);
                }
            }
            return Some(ws(rest.strip_prefix(']')?));
        }
        let end = s.find([',', '}', ' ', '\r', '\n', '\t'])?;
        let token = &s[..end];
        if !matches!(token, "true" | "false" | "null") {
            let digits = token.strip_prefix('-').unwrap_or(token);
            if digits.is_empty()
                || (digits.len() > 1 && digits.starts_with('0'))
                || !digits.bytes().all(|c| c.is_ascii_digit())
            {
                return None;
            }
        }
        Some(ws(&s[end..]))
    }

    let mut rest = ws(ws(content).strip_prefix('{')?);
    let mut seen = std::collections::HashSet::new();
    let mut admin = false;
    loop {
        let (key, next) = string(rest)?;
        if key.contains('\\') || !seen.insert(key) {
            return None;
        }
        rest = ws(next.strip_prefix(':')?);
        if key == KEY {
            admin = rest.starts_with("true");
        }
        rest = value(rest)?;
        if let Some(end) = rest.strip_prefix('}') {
            return ws(end).is_empty().then_some(admin);
        }
        rest = ws(rest.strip_prefix(',')?);
    }
}

pub(crate) fn parse_settings(content: &str) -> VeltSettings {
    let mut s = VeltSettings {
        default_run_as_admin: explicit_admin_default(content).unwrap_or(false),
        ..VeltSettings::default()
    };
    let bool_fields: [(&str, &mut bool); 33] = [
        (
            "mem_target_working_sets",
            &mut s.mem_clean_targets.working_sets,
        ),
        (
            "mem_target_low_standby",
            &mut s.mem_clean_targets.low_priority_standby,
        ),
        (
            "mem_target_full_standby",
            &mut s.mem_clean_targets.standby_list,
        ),
        ("mem_target_combine", &mut s.mem_clean_targets.combine_pages),
        (
            "mem_target_file_cache",
            &mut s.mem_clean_targets.system_file_cache,
        ),
        (
            "mem_target_modified",
            &mut s.mem_clean_targets.modified_page_list,
        ),
        ("floating_pill_enabled", &mut s.floating_pill_enabled),
        ("floating_pill_locked", &mut s.floating_pill_locked),
        ("floating_pill_show_bars", &mut s.floating_pill_show_bars),
        ("floating_pill_snap_edge", &mut s.floating_pill_snap_edge),
        (
            "floating_pill_auto_hide_fullscreen",
            &mut s.floating_pill_auto_hide_fullscreen,
        ),
        ("pill_click_through", &mut s.pill_click_through),
        (
            "taskbar_show_tray_preview",
            &mut s.taskbar_show_tray_preview,
        ),
        ("widget_show_labels", &mut s.widget_show_labels),
        ("launch_at_startup", &mut s.launch_at_startup),
        ("esc_closes_window", &mut s.esc_closes_window),
        ("always_on_top", &mut s.always_on_top),
        ("theme_dark", &mut s.theme_dark),
        ("theme_follow_system", &mut s.theme_follow_system),
        ("auto_check_update", &mut s.auto_check_update),
        ("auto_update", &mut s.auto_update),
        ("cpu_use_utility", &mut s.cpu_use_utility),
        ("leak_detection_enabled", &mut s.leak_detection_enabled),
        (
            "fullscreen_throttle_sampling",
            &mut s.fullscreen_throttle_sampling,
        ),
        (
            "fullscreen_silence_alerts",
            &mut s.fullscreen_silence_alerts,
        ),
        ("hover_pause_sort", &mut s.hover_pause_sort),
        ("proc_col_status", &mut s.proc_col_status),
        ("proc_col_gpu", &mut s.proc_col_gpu),
        ("proc_col_disk", &mut s.proc_col_disk),
        ("proc_col_net", &mut s.proc_col_net),
        ("proc_col_threads", &mut s.proc_col_threads),
        ("trim_on_tray_hide", &mut s.trim_on_tray_hide),
        ("hardware_acceleration", &mut s.hardware_acceleration),
    ];
    for (k, slot) in bool_fields {
        *slot = extract_bool(content, k, *slot);
    }
    let bounded_u8: [(&str, &mut u8, u8); 4] = [
        ("floating_pill_style", &mut s.floating_pill_style, 3),
        ("default_tab", &mut s.default_tab, 7),
        ("accent_color", &mut s.accent_color, 6),
        ("row_density", &mut s.row_density, 2),
    ];
    for (k, slot, max) in bounded_u8 {
        if let Some(v) = extract_u64(content, k).and_then(|v| u8::try_from(v).ok())
            && v <= max
        {
            *slot = v;
        }
    }
    if let Some(v) = extract_token(content, "floating_pill_surface") {
        s.floating_pill_surface = PillSurface::parse(v);
    }
    if let Some(v) = extract_token(content, "floating_pill_dblclick") {
        s.floating_pill_dblclick = PillDoubleClickAction::parse(v);
    }
    if let Some(v) = extract_token(content, "taskbar_layout_mode") {
        s.taskbar_layout_mode = TaskbarLayoutMode::parse(v);
    }
    if let Some(v) = extract_token(content, "widget_net_speed_order") {
        s.widget_net_speed_order = NetSpeedOrder::parse(v);
    }
    if let Some(v) = extract_token(content, "widget_density") {
        s.widget_density = WidgetDensity::parse(v);
    }
    if let Some(raw_order) = parse_string_array(content, "widget_metric_order") {
        let mut parsed = [WidgetMetric::Cpu; WIDGET_METRIC_COUNT];
        let mut seen = 0u8;
        let mut len = 0usize;
        for item in &raw_order {
            if let Some(metric) = WidgetMetric::parse(item) {
                let bit = metric.bit();
                if (seen & bit) == 0 && len < WIDGET_METRIC_COUNT {
                    seen |= bit;
                    parsed[len] = metric;
                    len += 1;
                    if len == WIDGET_METRIC_COUNT {
                        break;
                    }
                }
            }
        }
        s.widget_metric_order = WidgetMetricOrder::normalize(&parsed[..len]);
    }
    s.auto_clean_mem_threshold = extract_u64(content, "auto_clean_mem_threshold")
        .and_then(|v| u8::try_from(v).ok())
        .filter(|&v| matches!(v, 75 | 80 | 85 | 90));
    s.auto_clean_interval_mins = extract_u64(content, "auto_clean_interval_mins")
        .and_then(|v| u16::try_from(v).ok())
        .filter(|&v| matches!(v, 15 | 30 | 60));
    let x = extract_token(content, "floating_pill_x").and_then(|v| v.parse::<i32>().ok());
    let y = extract_token(content, "floating_pill_y").and_then(|v| v.parse::<i32>().ok());
    s.floating_pill_pos = x.zip(y);
    if let Some(v) = extract_u64(content, "floating_pill_opacity")
        .and_then(|v| u8::try_from(v).ok())
        .filter(|&v| (40..=100).contains(&v))
    {
        s.floating_pill_opacity = v;
    }
    s.floating_pill_metrics = extract_u64(content, "floating_pill_metrics")
        .and_then(|v| u8::try_from(v).ok())
        .map(MonitorMetrics::from_bits)
        .unwrap_or_else(|| {
            let mut bits = 0u8;
            for (k, bit) in [
                ("floating_pill_show_cpu", METRIC_CPU),
                ("floating_pill_show_mem", METRIC_MEM),
                ("floating_pill_show_net", METRIC_NET),
                ("floating_pill_show_gpu", METRIC_GPU),
            ] {
                if extract_bool(content, k, true) {
                    bits |= bit;
                }
            }
            MonitorMetrics::from_bits(bits)
        });
    if let Some(tb_enabled_tok) = extract_token(content, "taskbar_display_enabled") {
        s.taskbar_display_enabled = tb_enabled_tok == "true";
        if let Some(v) =
            extract_u64(content, "taskbar_display_metrics").and_then(|v| u8::try_from(v).ok())
        {
            s.taskbar_display_metrics = MonitorMetrics::from_bits(v);
        }
        if let Some(v) = extract_token(content, "taskbar_display_side")
            .or_else(|| extract_token(content, "pill_taskbar_side"))
        {
            s.taskbar_display_side = TaskbarDockSide::parse(v);
        }
        s.taskbar_display_auto_hide_fullscreen = extract_bool(
            content,
            "taskbar_display_auto_hide_fullscreen",
            s.taskbar_display_auto_hide_fullscreen,
        );
    } else {
        if let Some(v) = extract_token(content, "pill_taskbar_side") {
            s.taskbar_display_side = TaskbarDockSide::parse(v);
        }
        if extract_bool(content, "dock_to_taskbar", false) {
            s.taskbar_display_enabled = s.floating_pill_enabled;
            s.floating_pill_enabled = false;
            s.taskbar_display_metrics = s.floating_pill_metrics;
            s.taskbar_display_auto_hide_fullscreen = s.floating_pill_auto_hide_fullscreen;
        } else {
            s.taskbar_display_enabled = false;
        }
    }
    s.floating_pill_metrics = s
        .floating_pill_metrics
        .ensure_non_empty(FLOATING_SUPPORTED_METRICS, MonitorMetrics::DEFAULT_FLOATING);
    s.taskbar_display_metrics = s
        .taskbar_display_metrics
        .ensure_non_empty(TASKBAR_SUPPORTED_METRICS, MonitorMetrics::DEFAULT_TASKBAR);
    s.toggle_window_hotkey = extract_u64(content, "toggle_window_hotkey")
        .and_then(|v| u32::try_from(v).ok())
        .and_then(HotkeyConfig::decode);
    s.toggle_pill_hotkey = extract_u64(content, "toggle_pill_hotkey")
        .and_then(|v| u32::try_from(v).ok())
        .and_then(HotkeyConfig::decode);
    s.memory_clean_hotkey = extract_u64(content, "memory_clean_hotkey")
        .and_then(|v| u32::try_from(v).ok())
        .and_then(HotkeyConfig::decode);
    s.hunter_hotkey = extract_u64(content, "hunter_hotkey")
        .and_then(|v| u32::try_from(v).ok())
        .and_then(HotkeyConfig::decode);
    if let Some(v) = extract_u64(content, "cpu_alert_threshold")
        .and_then(|v| u8::try_from(v).ok())
        .filter(|&v| matches!(v, 70 | 85 | 95))
    {
        s.cpu_alert_threshold = v;
    }
    if let Some(v) = extract_u64(content, "mem_alert_threshold")
        .and_then(|v| u8::try_from(v).ok())
        .filter(|&v| matches!(v, 75 | 85 | 90))
    {
        s.mem_alert_threshold = v;
    }
    if let Some(v) = extract_token(content, "close_behavior").and_then(CloseBehavior::from_token) {
        s.close_behavior = v;
    }
    if let Some(v) = extract_token(content, "tray_icon_style") {
        s.tray_icon_style = TrayIconStyle::parse(v);
    }
    s.custom_accent_hex = extract_u64(content, "custom_accent_hex")
        .and_then(|v| u32::try_from(v).ok())
        .map(|v| v & 0x00FF_FFFF);
    if let Some(v) = extract_u64(content, "font_scale_pct")
        .and_then(|v| u8::try_from(v).ok())
        .filter(|&v| matches!(v, 95 | 100 | 110))
    {
        s.font_scale_pct = v;
    }
    if let Some(v) = extract_u64(content, "taskbar_font_scale_pct")
        .and_then(|v| u8::try_from(v).ok())
        .filter(|&v| (85..=160).contains(&v))
    {
        s.taskbar_font_scale_pct = v;
    }
    if let Some(v) =
        extract_u64(content, "sample_interval_ms").filter(|&v| matches!(v, 500 | 1000 | 2000))
    {
        s.sample_interval_ms = v;
    }
    s.selected_net_adapter_luid = extract_u64(content, "selected_net_adapter_luid");
    s.skipped_version = extract_json_string(content, "skipped_version")
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty());
    s.last_update_check = extract_u64(content, "last_update_check");
    if let Some(v) = parse_string_array(content, "leak_ignored_processes") {
        s.leak_ignored_processes = v;
    }
    if let Some(v) = extract_u64(content, "proc_extra_cols").and_then(|v| u32::try_from(v).ok()) {
        s.proc_extra_cols = v & EXTRA_COL_ALL_MASK;
    }
    if let Some(v) = extract_token(content, "byte_unit") {
        s.byte_unit = ByteUnit::parse(v);
    }
    if let Some(v) = extract_token(content, "language") {
        s.language = Language::parse(v);
    }
    // Existing settings.json without `onboarding_completed` belongs to an upgrading user.
    s.onboarding_completed = extract_bool(content, "onboarding_completed", true);
    s
}

impl VeltSettings {
    /// Resolves whether the UI should render in dark mode given the optional system preference.
    pub const fn effective_theme_dark(&self, system_dark: Option<bool>) -> bool {
        if self.theme_follow_system {
            match system_dark {
                Some(dark) => dark,
                None => self.theme_dark,
            }
        } else {
            self.theme_dark
        }
    }
}

/// Converts Windows `AppsUseLightTheme` DWORD (`0` = dark, `1` = light) into `Some(is_dark)`.
pub const fn parse_apps_use_light_theme(raw: u32) -> Option<bool> {
    match raw {
        0 => Some(true),
        1 => Some(false),
        _ => None,
    }
}

fn query_personalize_dark(value_name: PCWSTR) -> Option<bool> {
    let key = RegistryKey::open(HKEY_CURRENT_USER, PERSONALIZE_KEY, KEY_QUERY_VALUE)
        .ok()
        .flatten()?;
    let mut buf = [0u8; 4];
    let mut len = buf.len() as u32;
    let mut kind = REG_VALUE_TYPE::default();
    // SAFETY: key.0 is an open HKEY, value_name is NUL-terminated, and buf has 4 writable bytes.
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            value_name,
            None,
            Some(&mut kind),
            Some(buf.as_mut_ptr()),
            Some(&mut len),
        )
    };
    if status.is_err() || kind != REG_DWORD || len != 4 {
        return None;
    }
    parse_apps_use_light_theme(u32::from_le_bytes(buf))
}

/// Queries the current Windows app light/dark preference without heap allocations.
pub fn query_system_dark_mode() -> Option<bool> {
    query_personalize_dark(APPS_USE_LIGHT_THEME_VALUE)
}

/// Queries the current Windows taskbar/shell light/dark preference without heap allocations.
pub fn query_system_taskbar_dark_mode() -> Option<bool> {
    query_personalize_dark(SYSTEM_USES_LIGHT_THEME_VALUE)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsLoadOutcome {
    Loaded(VeltSettings),
    Missing(VeltSettings),
    LoadError(VeltSettings),
}

impl SettingsLoadOutcome {
    pub fn into_settings(self) -> VeltSettings {
        match self {
            Self::Loaded(s) | Self::Missing(s) | Self::LoadError(s) => s,
        }
    }

    pub const fn is_error(&self) -> bool {
        matches!(self, Self::LoadError(_))
    }
}

/// Loads settings and distinguishes a missing file from a read or parse error.
pub fn load_settings_checked_from(path: &std::path::Path) -> SettingsLoadOutcome {
    let content = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return SettingsLoadOutcome::Missing(VeltSettings::default());
        }
        Err(_) => return SettingsLoadOutcome::LoadError(VeltSettings::default()),
    };
    let trimmed = content.trim();
    if !validate_json_object(trimmed) {
        return SettingsLoadOutcome::LoadError(VeltSettings::default());
    }
    SettingsLoadOutcome::Loaded(parse_settings(trimmed))
}

/// Loads settings without resolving or migrating the user's data directory.
pub fn load_settings_from(path: &std::path::Path) -> VeltSettings {
    load_settings_checked_from(path).into_settings()
}

pub fn save_settings_to(path: &std::path::Path, settings: &VeltSettings) -> Result<(), CoreError> {
    crate::atomic_write_file(path, serialize_settings(settings).as_bytes())
        .map_err(|e| CoreError::Win32(e.raw_os_error().unwrap_or(5) as u32))
}

pub fn load_settings() -> VeltSettings {
    let Some(path) = settings_file_path() else {
        return VeltSettings::default();
    };
    load_settings_from(&path)
}

pub fn save_settings(settings: &VeltSettings) -> Result<(), CoreError> {
    let path = settings_file_path().ok_or(CoreError::NotFound)?;
    save_settings_to(&path, settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_enable_passive_visibility_without_automatic_system_changes() {
        let s = VeltSettings::default();
        assert!(s.proc_col_status && s.proc_col_gpu && s.proc_col_disk && s.proc_col_net);
        assert_eq!(s.tray_icon_style, TrayIconStyle::Sparkline);
        assert!(s.hover_pause_sort && s.leak_detection_enabled);
        assert!(s.hardware_acceleration && s.trim_on_tray_hide && s.auto_check_update);
        assert_eq!(s.floating_pill_metrics, MonitorMetrics::DEFAULT_FLOATING);
        assert_eq!(s.taskbar_display_metrics, MonitorMetrics::DEFAULT_TASKBAR);
        assert!(s.floating_pill_show_bars);
        assert!(s.floating_pill_snap_edge && s.floating_pill_auto_hide_fullscreen);
        assert!(s.taskbar_display_auto_hide_fullscreen);
        assert!(!s.launch_at_startup && !s.auto_update);
        assert!(!s.default_run_as_admin);
        assert!(!s.floating_pill_enabled && !s.taskbar_display_enabled && !s.always_on_top);
        assert!(!s.floating_pill_locked && !s.pill_click_through);
        assert!(
            !s.cpu_use_utility && !s.proc_col_threads && !s.theme_dark && !s.theme_follow_system
        );
        assert_eq!(s.proc_extra_cols, 0);
        assert_eq!(s.auto_clean_mem_threshold, None);
        assert_eq!(s.auto_clean_interval_mins, None);
        assert_eq!(s.mem_clean_targets, MemoryCleanTargets::gentle());
        assert_eq!(s.sample_interval_ms, 1000);
        assert_eq!(s.close_behavior, CloseBehavior::Ask);
    }

    #[test]
    fn missing_display_preferences_use_defaults_but_saved_choices_win() {
        let defaults = VeltSettings::default();
        assert_eq!(
            parse_settings("{}"),
            VeltSettings {
                onboarding_completed: true,
                ..defaults.clone()
            }
        );
        let legacy = parse_settings(r#"{"theme_dark": true}"#);
        assert!(legacy.proc_col_gpu && legacy.proc_col_net && legacy.theme_dark);
        assert!(!legacy.theme_follow_system);
        assert_eq!(parse_apps_use_light_theme(0), Some(true));
        assert_eq!(parse_apps_use_light_theme(1), Some(false));
        assert_eq!(parse_apps_use_light_theme(2), None);
        assert!(legacy.effective_theme_dark(Some(false)));
        // New configs default cpu_use_utility to false (% Processor Time), while explicit true/false in saved JSON is preserved.
        assert!(!legacy.cpu_use_utility);
        let explicit_false = parse_settings(r#"{"cpu_use_utility": false}"#);
        assert!(!explicit_false.cpu_use_utility);
        let explicit_true = parse_settings(r#"{"cpu_use_utility": true}"#);
        assert!(explicit_true.cpu_use_utility);
        let follow = parse_settings(r#"{"theme_dark": false, "theme_follow_system": true}"#);
        assert!(follow.theme_follow_system);
        assert!(follow.effective_theme_dark(Some(true)));
        assert!(!follow.effective_theme_dark(Some(false)));
        assert!(!follow.effective_theme_dark(None));
        assert_eq!(legacy.tray_icon_style, defaults.tray_icon_style);

        for raw in [
            r#"{"proc_col_gpu": false, "proc_col_net": false, "tray_icon_style": "app_icon"}"#,
            r#"{"proc_col_gpu": false, "proc_col_net": false, "tray_icon_style": 0}"#,
        ] {
            let saved = parse_settings(raw);
            assert!(!saved.proc_col_gpu && !saved.proc_col_net);
            assert_eq!(saved.tray_icon_style, TrayIconStyle::AppIcon);
            assert_eq!(parse_settings(&serialize_settings(&saved)), saved);
        }
        let partial = parse_settings(r#"{"proc_col_gpu": false}"#);
        assert!(!partial.proc_col_gpu && partial.proc_col_net);
    }

    #[test]
    fn hotkey_settings_default_and_invalid_values_are_disabled() {
        for raw in [
            "{}",
            r#"{"memory_clean_hotkey": null}"#,
            r#"{"memory_clean_hotkey": 77}"#,
            r#"{"memory_clean_hotkey": -1}"#,
            r#"{"memory_clean_hotkey": 4294967295}"#,
        ] {
            assert_eq!(parse_settings(raw).memory_clean_hotkey, None);
        }
        let parsed = parse_settings(r#"{"memory_clean_hotkey": 845}"#);
        assert_eq!(parsed.memory_clean_hotkey, HotkeyConfig::new(3, 0x4D));
        assert_eq!(parse_settings(&serialize_settings(&parsed)), parsed);
    }

    #[test]
    fn escape_close_defaults_and_saved_choices() {
        assert!(parse_settings("{}").esc_closes_window);
        for enabled in [false, true] {
            let settings = VeltSettings {
                esc_closes_window: enabled,
                ..VeltSettings::default()
            };
            assert_eq!(parse_settings(&serialize_settings(&settings)), settings);
        }
    }

    #[test]
    fn startup_values_are_owned_by_full_executable_path() {
        let exe = std::path::Path::new(r"C:\Apps\Velt\velt.exe");
        assert!(startup_command_matches(
            r#""C:\Apps\Velt\velt.exe" --no-elevate"#,
            exe
        ));
        assert!(startup_command_matches(
            r#""c:\apps\velt\VELT.EXE" --minimized"#,
            exe
        ));
        assert!(needs_run_at_startup_sync(
            "Velt",
            r#""C:\Apps\Velt\velt.exe" --no-elevate"#,
            exe
        ));
        assert!(needs_run_at_startup_sync(
            "Velt",
            r#""C:\Apps\Velt\velt.exe""#,
            exe
        ));
        assert!(needs_run_at_startup_sync(
            "Pulse",
            r#""C:\Apps\Velt\velt.exe" --no-elevate --minimized"#,
            exe
        ));
        assert!(!needs_run_at_startup_sync(
            "Velt",
            r#""C:\Apps\Velt\velt.exe" --no-elevate --minimized"#,
            exe
        ));
        assert!(!needs_run_at_startup_sync(
            "Velt",
            r#""D:\Other\velt.exe""#,
            exe
        ));
        for command in [
            r#""D:\Other\velt.exe""#,
            r#""C:\Apps\Velt\velt.exe" --other"#,
            "velt.exe",
        ] {
            assert!(!startup_command_matches(command, exe));
        }
    }

    #[test]
    fn default_run_permission_requires_unambiguous_explicit_consent() {
        for input in [
            "{}",
            r#"{"launch_at_startup":true}"#,
            r#"{"default_run_as_admin":"true"}"#,
            r#"{"default_run_as_admin":1}"#,
            r#"{"default_run_as_admin":true,}"#,
            r#"{"default_run_as_admin":true,"broken":}"#,
            r#"{"default_run_as_admin":true,"default_run_as_admin":false}"#,
            r#"{"default_run_as_admin":true,"default_run_as_admi\u006e":true}"#,
            r#"{"default_run_as_admin":trueX}"#,
            r#"{"nested":{"default_run_as_admin":true}}"#,
            r#"{"other":"\"default_run_as_admin\":true"}"#,
            r#"{"default_run_as_admin":true}{}"#,
        ] {
            assert!(
                !parse_settings_json(input).unwrap().default_run_as_admin,
                "{input}"
            );
        }
        let enabled = parse_settings_json(r#"{ "default_run_as_admin" : true }"#).unwrap();
        assert!(enabled.default_run_as_admin);
        let mut settings = enabled;
        // The legacy name-list parser trims the ends; keep escapes inside the item.
        settings.leak_ignored_processes = vec!["转义，\"\\\nexample.exe".into()];
        let saved = serialize_settings_json(&settings);
        assert_eq!(parse_settings_json(&saved), Some(settings));
        assert!(!VeltSettings::default().default_run_as_admin);
    }

    #[test]
    fn default_run_permission_excludes_unmarked_legacy_login() {
        let exe = std::path::Path::new(r"C:\Apps\Velt\velt.exe");
        assert!(unmarked_login_command(r#""C:\Apps\Velt\velt.exe""#, exe));
        assert!(unmarked_login_command(r"c:\apps\velt\velt.exe", exe));
        assert!(!unmarked_login_command(
            r#""C:\Apps\Velt\velt.exe" --no-elevate --minimized"#,
            exe
        ));
        assert!(!unmarked_login_command(r"C:\Other\velt.exe", exe));
    }

    #[test]
    fn settings_round_trip_serialization_and_parsing() {
        let s = VeltSettings {
            auto_clean_mem_threshold: Some(75),
            auto_clean_interval_mins: Some(30),
            mem_clean_targets: MemoryCleanTargets::deep(),
            floating_pill_enabled: true,
            floating_pill_metrics: MonitorMetrics::from_bits(METRIC_CPU | METRIC_NET | METRIC_DISK),
            floating_pill_locked: true,
            floating_pill_pos: Some((1240, 24)),
            floating_pill_style: 3,
            floating_pill_surface: PillSurface::CarbonDark,
            floating_pill_opacity: 82,
            floating_pill_show_bars: false,
            floating_pill_dblclick: PillDoubleClickAction::CleanMemory,
            floating_pill_snap_edge: false,
            floating_pill_auto_hide_fullscreen: false,
            pill_click_through: true,
            taskbar_display_enabled: true,
            taskbar_display_metrics: MonitorMetrics::from_bits(
                METRIC_MEM | METRIC_GPU | METRIC_DISK,
            ),
            taskbar_layout_mode: TaskbarLayoutMode::DualRow,
            taskbar_display_side: TaskbarDockSide::Center,
            taskbar_show_tray_preview: true,
            taskbar_display_auto_hide_fullscreen: false,
            taskbar_font_scale_pct: 130,
            widget_net_speed_order: NetSpeedOrder::DownloadTop,
            widget_metric_order: WidgetMetricOrder::normalize(&[
                WidgetMetric::Network,
                WidgetMetric::Cpu,
                WidgetMetric::Memory,
            ]),
            widget_density: WidgetDensity::Compact,
            widget_show_labels: false,
            launch_at_startup: true,
            close_behavior: CloseBehavior::Exit,
            esc_closes_window: false,
            toggle_window_hotkey: HotkeyConfig::new(6, 0x56),
            toggle_pill_hotkey: HotkeyConfig::new(6, 0x46),
            memory_clean_hotkey: HotkeyConfig::new(3, 0x4D),
            hunter_hotkey: HotkeyConfig::new(6, 0x48),
            always_on_top: true,
            default_run_as_admin: true,
            default_tab: 7,
            tray_icon_style: TrayIconStyle::Number,
            theme_dark: true,
            theme_follow_system: true,
            accent_color: 6,
            custom_accent_hex: Some(0x3B82F6),
            row_density: 0,
            font_scale_pct: 110,
            sample_interval_ms: 500,
            auto_check_update: false,
            auto_update: true,
            skipped_version: Some("v0.2.9".to_owned()),
            last_update_check: Some(1_765_504_242),
            selected_net_adapter_luid: Some(0x0006_0000_0001_0000),
            cpu_use_utility: true,
            leak_detection_enabled: false,
            cpu_alert_threshold: 70,
            mem_alert_threshold: 75,
            fullscreen_throttle_sampling: false,
            fullscreen_silence_alerts: false,
            leak_ignored_processes: vec!["chrome.exe".to_owned(), "node.exe".to_owned()],
            hover_pause_sort: false,
            proc_col_status: false,
            proc_col_gpu: true,
            proc_col_disk: false,
            proc_col_net: true,
            proc_col_threads: true,
            proc_extra_cols: EXTRA_COL_RUNTIME | EXTRA_COL_COMMAND_LINE | EXTRA_COL_POWER_USAGE,
            byte_unit: ByteUnit::BinaryIec,
            trim_on_tray_hide: false,
            hardware_acceleration: false,
            language: Language::EnUs,
            onboarding_completed: true,
        };
        let raw = serialize_settings(&s);
        assert_eq!(parse_settings(&raw), s);

        let def = VeltSettings::default();
        assert_eq!(parse_settings(&serialize_settings(&def)), def);
        assert_eq!(
            parse_settings("{}"),
            VeltSettings {
                onboarding_completed: true,
                ..def
            }
        );
        assert_eq!(parse_settings(r#"{"default_tab": 8}"#).default_tab, 0);
        assert_eq!(parse_settings(r#"{"default_tab": 99}"#).default_tab, 0);
    }

    #[test]
    fn parser_handles_whitespace_before_colon_and_escaped_string_arrays() {
        let raw = r#"{
            "theme_dark"  :  true,
            "accent_color" : 6,
            "custom_accent_hex" : 11141375,
            "leak_ignored_processes" : [ "foo \"bar\".exe", "C:\\Tools\\app.exe" ]
        }"#;
        let parsed = parse_settings(raw);
        assert!(parsed.theme_dark);
        assert_eq!(parsed.accent_color, 6);
        assert_eq!(parsed.custom_accent_hex, Some(0xAA00FF));
        assert_eq!(
            parsed.leak_ignored_processes,
            vec!["foo \"bar\".exe".to_owned(), r"C:\Tools\app.exe".to_owned()]
        );
        assert!(
            parse_string_array(
                r#"{"leak_ignored_processes": ["unterminated""#,
                "leak_ignored_processes"
            )
            .is_none()
        );
    }

    #[test]
    fn load_settings_checked_distinguishes_loaded_missing_and_error() {
        let dir =
            std::env::temp_dir().join(format!("velt_settings_checked_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let missing = dir.join("missing.json");
        assert!(matches!(
            load_settings_checked_from(&missing),
            SettingsLoadOutcome::Missing(_)
        ));

        let corrupt = dir.join("corrupt.json");
        std::fs::write(&corrupt, "{ truncated").unwrap();
        assert!(matches!(
            load_settings_checked_from(&corrupt),
            SettingsLoadOutcome::LoadError(_)
        ));

        let valid = dir.join("valid.json");
        let expected = VeltSettings {
            accent_color: 6,
            custom_accent_hex: Some(0x123456),
            ..VeltSettings::default()
        };
        save_settings_to(&valid, &expected).unwrap();
        assert_eq!(
            load_settings_checked_from(&valid),
            SettingsLoadOutcome::Loaded(expected)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_file_save_and_load_round_trip_preserves_all_fields() {
        let dir = std::env::temp_dir().join(format!("velt_settings_test_{}", std::process::id()));
        let path = dir.join("settings.json");
        let _ = std::fs::remove_dir_all(&dir);

        let custom = VeltSettings {
            auto_clean_mem_threshold: Some(85),
            auto_clean_interval_mins: Some(60),
            mem_clean_targets: MemoryCleanTargets {
                working_sets: true,
                low_priority_standby: false,
                standby_list: true,
                combine_pages: true,
                system_file_cache: false,
                modified_page_list: true,
            },
            floating_pill_enabled: true,
            floating_pill_metrics: MonitorMetrics::from_bits(METRIC_MEM | METRIC_GPU),
            floating_pill_locked: true,
            floating_pill_pos: Some((-320, 480)),
            floating_pill_style: 2,
            floating_pill_surface: PillSurface::Frosted,
            floating_pill_opacity: 72,
            floating_pill_show_bars: false,
            floating_pill_dblclick: PillDoubleClickAction::CycleStyle,
            floating_pill_snap_edge: false,
            floating_pill_auto_hide_fullscreen: false,
            pill_click_through: true,
            taskbar_display_enabled: true,
            taskbar_display_metrics: MonitorMetrics::from_bits(
                METRIC_CPU | METRIC_NET | METRIC_DISK,
            ),
            taskbar_layout_mode: TaskbarLayoutMode::SplitDual,
            taskbar_display_side: TaskbarDockSide::Right,
            taskbar_show_tray_preview: false,
            taskbar_display_auto_hide_fullscreen: false,
            taskbar_font_scale_pct: 150,
            widget_net_speed_order: NetSpeedOrder::DownloadTop,
            widget_metric_order: WidgetMetricOrder::normalize(&[
                WidgetMetric::Gpu,
                WidgetMetric::Memory,
                WidgetMetric::Network,
            ]),
            widget_density: WidgetDensity::Comfortable,
            widget_show_labels: false,
            launch_at_startup: true,
            close_behavior: CloseBehavior::MinimizeToTray,
            esc_closes_window: false,
            toggle_window_hotkey: None,
            toggle_pill_hotkey: HotkeyConfig::new(3, 0x50),
            memory_clean_hotkey: HotkeyConfig::new(6, 0x76),
            hunter_hotkey: None,
            always_on_top: true,
            default_run_as_admin: true,
            default_tab: 7,
            tray_icon_style: TrayIconStyle::Sparkline,
            theme_dark: true,
            theme_follow_system: false,
            accent_color: 2,
            custom_accent_hex: None,
            row_density: 2,
            font_scale_pct: 95,
            sample_interval_ms: 2000,
            auto_check_update: false,
            auto_update: true,
            skipped_version: None,
            last_update_check: Some(1_765_500_000),
            selected_net_adapter_luid: Some(123456789),
            cpu_use_utility: true,
            leak_detection_enabled: false,
            cpu_alert_threshold: 95,
            mem_alert_threshold: 90,
            fullscreen_throttle_sampling: true,
            fullscreen_silence_alerts: false,
            leak_ignored_processes: vec!["foo.exe".to_owned()],
            hover_pause_sort: false,
            proc_col_status: false,
            proc_col_gpu: true,
            proc_col_disk: false,
            proc_col_net: true,
            proc_col_threads: true,
            proc_extra_cols: EXTRA_COL_ALL_MASK,
            byte_unit: ByteUnit::DecimalSi,
            trim_on_tray_hide: false,
            hardware_acceleration: false,
            language: Language::ZhCn,
            onboarding_completed: true,
        };

        save_settings_to(&path, &custom).expect("save settings");
        let loaded = load_settings_from(&path);
        assert_eq!(loaded, custom);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_dock_to_taskbar_migrates_seamlessly_to_independent_taskbar_display() {
        let legacy_docked = parse_settings(
            r#"{
              "floating_pill_enabled": true,
              "dock_to_taskbar": true,
              "pill_taskbar_side": "right",
              "floating_pill_show_cpu": true,
              "floating_pill_show_mem": false,
              "floating_pill_show_net": true,
              "floating_pill_show_gpu": false,
              "floating_pill_auto_hide_fullscreen": false
            }"#,
        );
        assert!(!legacy_docked.floating_pill_enabled);
        assert!(legacy_docked.taskbar_display_enabled);
        assert_eq!(legacy_docked.taskbar_display_side, TaskbarDockSide::Right);
        assert!(!legacy_docked.taskbar_display_auto_hide_fullscreen);
        assert_eq!(
            legacy_docked.taskbar_display_metrics,
            MonitorMetrics::from_bits(METRIC_CPU | METRIC_NET)
        );
        assert_eq!(
            legacy_docked.floating_pill_metrics,
            MonitorMetrics::from_bits(METRIC_CPU | METRIC_NET)
        );

        let legacy_floating = parse_settings(
            r#"{
              "floating_pill_enabled": true,
              "dock_to_taskbar": false,
              "floating_pill_show_cpu": true,
              "floating_pill_show_mem": true,
              "floating_pill_show_net": false,
              "floating_pill_show_gpu": true
            }"#,
        );
        assert!(legacy_floating.floating_pill_enabled);
        assert!(!legacy_floating.taskbar_display_enabled);
        assert_eq!(
            legacy_floating.floating_pill_metrics,
            MonitorMetrics::from_bits(METRIC_CPU | METRIC_MEM | METRIC_GPU)
        );
        assert_eq!(
            legacy_floating.taskbar_display_metrics,
            MonitorMetrics::DEFAULT_TASKBAR
        );

        let legacy_docked_but_off = parse_settings(
            r#"{
              "floating_pill_enabled": false,
              "dock_to_taskbar": true
            }"#,
        );
        assert!(!legacy_docked_but_off.floating_pill_enabled);
        assert!(!legacy_docked_but_off.taskbar_display_enabled);
    }

    #[test]
    fn floating_and_taskbar_metrics_stay_independent_when_both_enabled() {
        let mut s = VeltSettings {
            floating_pill_enabled: true,
            taskbar_display_enabled: true,
            floating_pill_metrics: MonitorMetrics::from_bits(METRIC_CPU | METRIC_GPU),
            taskbar_display_metrics: MonitorMetrics::from_bits(METRIC_NET | METRIC_DISK),
            ..VeltSettings::default()
        };
        s.floating_pill_metrics.toggle(METRIC_DISK);
        assert!(s.floating_pill_metrics.has(METRIC_DISK));
        assert!(!s.taskbar_display_metrics.has(METRIC_CPU));
        assert_eq!(parse_settings(&serialize_settings(&s)), s);
    }

    #[test]
    fn settings_replace_atomically_and_report_blocked_destinations() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("velt-settings-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("settings.json");
        let first = VeltSettings::default();
        assert!(save_settings_to(&path, &first).is_ok());
        let next = VeltSettings {
            theme_dark: !first.theme_dark,
            ..first
        };
        assert!(save_settings_to(&path, &next).is_ok());
        assert_eq!(load_settings_from(&path), next);
        let blocked = dir.join("blocked.json");
        std::fs::create_dir_all(&blocked)?;
        assert!(save_settings_to(&blocked, &next).is_err());
        assert_eq!(std::fs::read_dir(&dir)?.count(), 2);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn close_behavior_three_state_round_trip_and_legacy_fallback() {
        for behavior in [
            CloseBehavior::Ask,
            CloseBehavior::MinimizeToTray,
            CloseBehavior::Exit,
        ] {
            let s = VeltSettings {
                close_behavior: behavior,
                ..VeltSettings::default()
            };
            let raw = serialize_settings(&s);
            assert_eq!(parse_settings(&raw).close_behavior, behavior);
        }

        assert_eq!(
            parse_settings(r#"{"close_to_tray": true}"#).close_behavior,
            CloseBehavior::Ask
        );
        assert_eq!(
            parse_settings(r#"{"close_to_tray": false}"#).close_behavior,
            CloseBehavior::Ask
        );
        assert_eq!(
            parse_settings(r#"{"minimize_to_tray": true}"#).close_behavior,
            CloseBehavior::Ask
        );
        assert_eq!(
            parse_settings(r#"{"minimize_to_tray": false}"#).close_behavior,
            CloseBehavior::Ask
        );
        assert_eq!(
            parse_settings(r#"{"close_to_tray": true, "close_behavior": "exit"}"#).close_behavior,
            CloseBehavior::Exit
        );
        assert_eq!(VeltSettings::default().close_behavior, CloseBehavior::Ask);
    }

    #[test]
    fn update_policy_and_update_metadata_round_trip() {
        let mut s = VeltSettings::default();
        assert_eq!(s.effective_update_policy(), UpdatePolicy::Notify);
        assert_eq!(s.skipped_version, None);
        assert_eq!(s.last_update_check, None);

        s.set_update_policy(UpdatePolicy::Auto);
        assert!(s.auto_check_update && s.auto_update);
        assert_eq!(s.effective_update_policy(), UpdatePolicy::Auto);

        s.set_update_policy(UpdatePolicy::Manual);
        assert!(!s.auto_check_update && !s.auto_update);
        assert_eq!(s.effective_update_policy(), UpdatePolicy::Manual);

        // Legacy combination where auto_update=true but auto_check_update=false still resolves to Auto
        s.auto_update = true;
        assert_eq!(s.effective_update_policy(), UpdatePolicy::Auto);

        s.skipped_version = Some("v0.2.9-rc\"1\\beta".to_owned());
        s.last_update_check = Some(1_765_504_242);
        let raw = serialize_settings(&s);
        let parsed = parse_settings(&raw);
        assert_eq!(
            parsed.skipped_version.as_deref(),
            Some("v0.2.9-rc\"1\\beta")
        );
        assert_eq!(parsed.last_update_check, Some(1_765_504_242));
    }

    #[test]
    fn migrates_legacy_pulse_data_dir_when_velt_dir_missing() {
        let root = std::env::temp_dir().join(format!("velt_migrate_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let legacy = root.join("Pulse");
        let velt = root.join("Velt");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("settings.json"), r#"{"theme_dark": true}"#).unwrap();

        migrate_legacy_data_dir(&velt, &legacy);

        assert!(velt.join("settings.json").is_file());
        assert_eq!(
            std::fs::read_to_string(velt.join("settings.json")).unwrap(),
            r#"{"theme_dark": true}"#
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reset_proc_columns_restores_defaults() {
        let mut s = VeltSettings {
            proc_col_status: false,
            proc_col_gpu: false,
            proc_col_disk: false,
            proc_col_net: false,
            proc_col_threads: true,
            proc_extra_cols: EXTRA_COL_ALL_MASK,
            ..VeltSettings::default()
        };
        s.reset_proc_columns();
        assert!(s.proc_col_status);
        assert!(s.proc_col_gpu);
        assert!(s.proc_col_disk);
        assert!(s.proc_col_net);
        assert!(!s.proc_col_threads);
        assert_eq!(s.proc_extra_cols, 0);
    }

    #[test]
    fn tray_icon_style_and_pill_click_through_persist_across_round_trip() {
        for style in [
            TrayIconStyle::AppIcon,
            TrayIconStyle::Sparkline,
            TrayIconStyle::Bar,
            TrayIconStyle::Number,
        ] {
            let s = VeltSettings {
                tray_icon_style: style,
                pill_click_through: style != TrayIconStyle::AppIcon,
                ..VeltSettings::default()
            };
            let raw = serialize_settings(&s);
            let parsed = parse_settings(&raw);
            assert_eq!(parsed.tray_icon_style, style);
            assert_eq!(parsed.pill_click_through, s.pill_click_through);
        }
        assert_eq!(
            parse_settings(r#"{"tray_icon_style": 0}"#).tray_icon_style,
            TrayIconStyle::AppIcon
        );
        assert_eq!(
            parse_settings(r#"{"tray_icon_style": 1}"#).tray_icon_style,
            TrayIconStyle::Bar
        );
        assert_eq!(
            parse_settings(r#"{"tray_icon_style": 2}"#).tray_icon_style,
            TrayIconStyle::Number
        );
    }

    #[test]
    fn language_and_onboarding_settings_roundtrip_and_upgrade_defaults() {
        let fresh = VeltSettings::default();
        assert_eq!(fresh.language, Language::Auto);
        assert!(!fresh.onboarding_completed);

        // Missing file => fresh user => onboarding_completed == false.
        let tmp_missing = std::env::temp_dir().join("velt_test_missing_onboarding_settings.json");
        let _ = std::fs::remove_file(&tmp_missing);
        let outcome = load_settings_checked_from(&tmp_missing);
        assert!(matches!(outcome, SettingsLoadOutcome::Missing(_)));
        assert!(!outcome.into_settings().onboarding_completed);

        // Existing v0.3.0 file without `onboarding_completed` => upgraded user => true.
        let legacy = parse_settings(r#"{"theme_dark": true}"#);
        assert_eq!(legacy.language, Language::Auto);
        assert!(legacy.onboarding_completed);

        // Explicit false is preserved.
        let explicit_false = parse_settings(r#"{"onboarding_completed": false}"#);
        assert!(!explicit_false.onboarding_completed);

        // Language serialization, deserialization, and unknown fallback.
        for (lang, expected_code) in [
            (Language::Auto, "auto"),
            (Language::ZhCn, "zh-CN"),
            (Language::EnUs, "en-US"),
        ] {
            let s = VeltSettings {
                language: lang,
                onboarding_completed: lang != Language::Auto,
                ..VeltSettings::default()
            };
            let json = serialize_settings(&s);
            assert!(json.contains(&format!("\"language\": \"{expected_code}\"")));
            let parsed = parse_settings(&json);
            assert_eq!(parsed.language, lang);
            assert_eq!(parsed.onboarding_completed, s.onboarding_completed);
        }
        assert_eq!(
            parse_settings(r#"{"language": "xx-YY"}"#).language,
            Language::Auto
        );
    }

    #[test]
    fn widget_customization_defaults_roundtrip_and_normalization() {
        let def = VeltSettings::default();
        assert_eq!(def.widget_net_speed_order, NetSpeedOrder::UploadTop);
        assert_eq!(def.widget_density, WidgetDensity::Standard);
        assert!(def.widget_show_labels);
        assert_eq!(def.widget_metric_order, WidgetMetricOrder::default());

        // Legacy settings.json without new keys cleanly deserializes to defaults.
        let legacy =
            parse_settings(r#"{"floating_pill_enabled": true, "floating_pill_opacity": 85}"#);
        assert_eq!(legacy.widget_net_speed_order, NetSpeedOrder::UploadTop);
        assert_eq!(legacy.widget_density, WidgetDensity::Standard);
        assert!(legacy.widget_show_labels);
        assert_eq!(legacy.widget_metric_order, WidgetMetricOrder::default());
        assert_eq!(legacy.floating_pill_opacity, 85);

        // Full roundtrip with custom order, DownloadTop, Compact, labels off.
        let custom_order = WidgetMetricOrder::normalize(&[
            WidgetMetric::Network,
            WidgetMetric::Gpu,
            WidgetMetric::Cpu,
            WidgetMetric::Network, // duplicate ignored
        ]);
        assert_eq!(
            custom_order.as_slice(),
            &[
                WidgetMetric::Network,
                WidgetMetric::Gpu,
                WidgetMetric::Cpu,
                WidgetMetric::Memory,
                WidgetMetric::Disk,
                WidgetMetric::Npu,
                WidgetMetric::Temperature,
            ]
        );
        let custom = VeltSettings {
            widget_net_speed_order: NetSpeedOrder::DownloadTop,
            widget_metric_order: custom_order,
            widget_density: WidgetDensity::Compact,
            widget_show_labels: false,
            floating_pill_opacity: 95,
            ..VeltSettings::default()
        };
        let raw = serialize_settings(&custom);
        let parsed = parse_settings(&raw);
        assert_eq!(parsed.widget_net_speed_order, NetSpeedOrder::DownloadTop);
        assert_eq!(parsed.widget_metric_order, custom_order);
        assert_eq!(parsed.widget_density, WidgetDensity::Compact);
        assert!(!parsed.widget_show_labels);
        assert_eq!(parsed.floating_pill_opacity, 95);

        // Partial/unknown JSON metric array deduplicates and fills missing metrics.
        let partial = parse_settings(
            r#"{"widget_metric_order": ["temp", "cpu", "unknown_metric", "cpu"], "widget_density": "comfortable", "widget_net_speed_order": "download_top", "widget_show_labels": false}"#,
        );
        assert_eq!(partial.widget_density, WidgetDensity::Comfortable);
        assert_eq!(partial.widget_net_speed_order, NetSpeedOrder::DownloadTop);
        assert!(!partial.widget_show_labels);
        assert_eq!(
            partial.widget_metric_order.as_slice()[0],
            WidgetMetric::Temperature
        );
        assert_eq!(partial.widget_metric_order.as_slice()[1], WidgetMetric::Cpu);
        assert_eq!(
            partial.widget_metric_order.as_slice().len(),
            WIDGET_METRIC_COUNT
        );

        // Duplicates before unique tokens must not truncate later valid metrics (F8).
        let dedup_before_cap = parse_settings(
            r#"{"widget_metric_order": ["gpu", "gpu", "gpu", "gpu", "gpu", "gpu", "gpu", "network", "memory", "cpu"]}"#,
        );
        assert_eq!(
            &dedup_before_cap.widget_metric_order.as_slice()[..4],
            &[
                WidgetMetric::Gpu,
                WidgetMetric::Network,
                WidgetMetric::Memory,
                WidgetMetric::Cpu
            ]
        );

        // Empty or unsupported-only metric masks fall back to non-empty defaults on load (F7).
        let empty_masks = parse_settings(
            r#"{"floating_pill_enabled": true, "floating_pill_metrics": 0, "taskbar_display_enabled": true, "taskbar_display_metrics": 0}"#,
        );
        assert_eq!(
            empty_masks.floating_pill_metrics,
            MonitorMetrics::DEFAULT_FLOATING
        );
        assert_eq!(
            empty_masks.taskbar_display_metrics,
            MonitorMetrics::DEFAULT_TASKBAR
        );
        let unsupported_taskbar = parse_settings(
            r#"{"taskbar_display_enabled": true, "taskbar_display_metrics": 32}"#, // METRIC_NPU only
        );
        assert_eq!(
            unsupported_taskbar.taskbar_display_metrics,
            MonitorMetrics::DEFAULT_TASKBAR
        );
    }

    #[test]
    fn widget_metric_move_and_non_empty_toggle_invariants() {
        let mut order = WidgetMetricOrder::default();
        assert!(!order.can_move_up_within(WidgetMetric::Cpu, FLOATING_SUPPORTED_METRICS));
        assert!(!order.move_up_within(WidgetMetric::Cpu, FLOATING_SUPPORTED_METRICS));
        assert!(order.can_move_down_within(WidgetMetric::Cpu, FLOATING_SUPPORTED_METRICS));
        assert!(order.move_down_within(WidgetMetric::Cpu, FLOATING_SUPPORTED_METRICS));
        assert_eq!(order.as_slice()[0], WidgetMetric::Memory);
        assert_eq!(order.as_slice()[1], WidgetMetric::Cpu);
        assert!(order.move_up_within(WidgetMetric::Cpu, FLOATING_SUPPORTED_METRICS));
        assert_eq!(order.as_slice()[0], WidgetMetric::Cpu);

        // Moving Npu up within FLOATING_SUPPORTED_METRICS skips unsupported Disk.
        assert!(order.move_up_within(WidgetMetric::Npu, FLOATING_SUPPORTED_METRICS));
        assert!(
            order.index_of(WidgetMetric::Npu).unwrap() < order.index_of(WidgetMetric::Gpu).unwrap()
        );
        assert!(!order.can_move_down_within(WidgetMetric::Temperature, FLOATING_SUPPORTED_METRICS));

        // Non-empty toggle refuses to disable the last enabled metric.
        let mut metrics = MonitorMetrics::from_bits(METRIC_CPU | METRIC_MEM);
        assert!(metrics.toggle_non_empty(METRIC_MEM, FLOATING_SUPPORTED_METRICS));
        assert_eq!(metrics.bits(), METRIC_CPU);
        assert!(!metrics.toggle_non_empty(METRIC_CPU, FLOATING_SUPPORTED_METRICS));
        assert_eq!(metrics.bits(), METRIC_CPU);
        assert!(metrics.toggle_non_empty(METRIC_NET, FLOATING_SUPPORTED_METRICS));
        assert_eq!(metrics.bits(), METRIC_CPU | METRIC_NET);
    }

    #[test]
    fn widget_metric_move_to_visible_slot_preserves_unsupported_metrics() {
        let taskbar_supported = [
            WidgetMetric::Cpu,
            WidgetMetric::Memory,
            WidgetMetric::Network,
            WidgetMetric::Gpu,
            WidgetMetric::Disk,
        ];
        let floating_supported = [
            WidgetMetric::Cpu,
            WidgetMetric::Memory,
            WidgetMetric::Network,
            WidgetMetric::Gpu,
            WidgetMetric::Npu,
            WidgetMetric::Temperature,
        ];

        // 5-item taskbar subset: default order is [Cpu, Memory, Network, Gpu, Disk, Npu, Temperature].
        let mut order = WidgetMetricOrder::default();
        // Same slot is a no-op.
        assert!(!order.move_to_visible_slot(WidgetMetric::Cpu, 0, &taskbar_supported));
        assert!(!order.move_to_visible_slot(WidgetMetric::Disk, 4, &taskbar_supported));
        // Unsupported metric is a no-op.
        assert!(!order.move_to_visible_slot(WidgetMetric::Npu, 0, &taskbar_supported));

        // Move Disk (slot 4) to first slot (0). Npu and Temperature stay at indices 5 and 6.
        assert!(order.move_to_visible_slot(WidgetMetric::Disk, 0, &taskbar_supported));
        assert_eq!(
            order.as_slice(),
            &[
                WidgetMetric::Disk,
                WidgetMetric::Cpu,
                WidgetMetric::Memory,
                WidgetMetric::Network,
                WidgetMetric::Gpu,
                WidgetMetric::Npu,
                WidgetMetric::Temperature,
            ]
        );

        // Move Cpu (slot 1) to last slot (out-of-bounds clamped to 4).
        assert!(order.move_to_visible_slot(WidgetMetric::Cpu, 99, &taskbar_supported));
        assert_eq!(
            order.as_slice(),
            &[
                WidgetMetric::Disk,
                WidgetMetric::Memory,
                WidgetMetric::Network,
                WidgetMetric::Gpu,
                WidgetMetric::Cpu,
                WidgetMetric::Npu,
                WidgetMetric::Temperature,
            ]
        );

        // 6-item floating subset: Disk is unsupported and sits at index 0.
        // Visible floating order is [Memory(0), Network(1), Gpu(2), Cpu(3), Npu(4), Temperature(5)].
        assert!(!order.move_to_visible_slot(WidgetMetric::Disk, 2, &floating_supported));
        assert!(!order.move_to_visible_slot(WidgetMetric::Gpu, 2, &floating_supported));

        // Move Temperature (slot 5) to slot 0; Disk must remain untouched at index 0.
        assert!(order.move_to_visible_slot(WidgetMetric::Temperature, 0, &floating_supported));
        assert_eq!(
            order.as_slice(),
            &[
                WidgetMetric::Disk,
                WidgetMetric::Temperature,
                WidgetMetric::Memory,
                WidgetMetric::Network,
                WidgetMetric::Gpu,
                WidgetMetric::Cpu,
                WidgetMetric::Npu,
            ]
        );

        // Move Memory (slot 1) down to slot 4; Disk stays at index 0.
        assert!(order.move_to_visible_slot(WidgetMetric::Memory, 4, &floating_supported));
        assert_eq!(
            order.as_slice(),
            &[
                WidgetMetric::Disk,
                WidgetMetric::Temperature,
                WidgetMetric::Network,
                WidgetMetric::Gpu,
                WidgetMetric::Cpu,
                WidgetMetric::Memory,
                WidgetMetric::Npu,
            ]
        );
    }

    #[test]
    fn settings_parser_rejects_broken_json_invalid_bool_and_nested_duplicates() {
        let dir = std::env::temp_dir().join(format!("velt-settings-strict-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, "{broken}").unwrap();
        assert!(matches!(
            load_settings_checked_from(&path),
            SettingsLoadOutcome::LoadError(_)
        ));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{broken}");

        // Nested duplicate keys must not override or fabricate top-level fields.
        let nested = r#"{"nested": {"always_on_top": true}, "cpu_use_utility": false}"#;
        let parsed = parse_settings_json(nested).expect("valid json object");
        assert!(!parsed.always_on_top);
        assert!(!parsed.cpu_use_utility);

        // Invalid boolean literal should keep the field default instead of forcing false.
        let bad_bool = r#"{"hover_pause_sort": "not_a_bool"}"#;
        let parsed_bad = parse_settings_json(bad_bool).expect("valid json object");
        assert_eq!(
            parsed_bad.hover_pause_sort,
            VeltSettings::default().hover_pause_sort
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_json_object_handles_utf16_surrogate_pairs() {
        assert!(validate_json_object(r#"{"note":"\uD83D\uDE00"}"#));
        assert!(validate_json_object(r#"{"note":"a\uD83D\uDE00b"}"#));
        assert!(!validate_json_object(r#"{"note":"\uD83D"}"#));
        assert!(!validate_json_object(r#"{"note":"\uDE00"}"#));
        assert!(!validate_json_object(r#"{"note":"\uD83D\u0041"}"#));
        assert!(!validate_json_object(r#"{"note":"\uD83Dx"}"#));
    }
}
