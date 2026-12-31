//! Direct2D/DirectWrite UI and `taffy` Flexbox layout engine for Velt.
//!
//! Renders the main window, virtualized tables, performance charts, and floating pill
//! with hardware-first Direct2D and automatic software rasterization fallback.

pub mod components;
pub mod menu;
pub mod painter;
pub mod pill;
#[cfg(feature = "plus")]
pub mod plus;
pub mod theme;
pub mod themes;

mod accessibility;
mod animations;
mod brand_icon;
mod context_menu;
mod dialogs;
mod header;
mod input_host;
mod memory_motion;
mod motion;
mod onboarding;
mod overlay_navigation;
mod paint;
mod process_motion;
mod scroll_ops;
mod shell_layout;
mod table_disclosure;
mod tabs;
mod toast;
mod ui_ctor;
mod ui_feedback;
pub use ui_feedback::ToastTone;
mod title_tooltip;
mod ui_misc;
mod ui_shell;
mod ui_state_ops;

#[cfg(test)]
mod allocation_tests;
#[cfg(test)]
mod settings_audit_screenshots;
use velt_core::Fixed;
#[cfg(test)]
use velt_core::{SessionState, StartupSource, now_unix_secs};

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use components::scroll::ScrollState;
pub use components::text_input::{
    FocusedInput, InputSlot, TextInputManager, clamp_char_boundary, next_char_boundary,
    next_word_boundary, pop_word_segment, prev_char_boundary, prev_word_boundary,
};
use components::widgets;
pub use components::widgets::set_alert_thresholds;
use painter::{FontStyle, Painter, Rect, RenderPreference, SidebarIcon, TextAlign};
#[cfg(feature = "plus")]
pub use plus::{
    ForceClosePending, PlusAuditView, PlusDriverFilter, PlusEtwView, PlusKernelTab,
    PlusRuleDraftKind, PlusSection, PlusServiceStatus, PlusUiState,
};
use shell_layout::ShellLayout;
use theme::{AccentColor, Theme, ThemeId, ThemeMode, ThemeStyle};
use velt_core::{
    ByteUnit, CloseBehavior, DiskSmartHealth, HistoryPoint, IconCache, IoPriority, ListeningPort,
    MemoryCleanLogEntry, MemoryCleanTargets, MemoryOverview, ModuleInfo, ONE_DAY_SECS,
    PortProtocol, PriorityClass, ProcessDetail, ProcessEnvInfo, ProcessHandleItem, SEVEN_DAYS_SECS,
    ServiceInfo, SmartHealthStatus, StartupItem, ThreadInfo, TrustReport, UserSession,
    WaitChainReport, WatchdogRule,
};
use velt_state::{
    AppState, DrawerTab, PortDisplayItem, PortProtoFilter, PortStateFilter, ProcessFilter,
    ProcessListItem, SortColumn, UserSessionRow, ViewMode,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Processes,
    Performance,
    Startup,
    Users,
    Services,
    Hunter,
    MemoryCleaner,
    Settings,
    #[cfg(feature = "plus")]
    Kernel,
}

impl ActiveTab {
    fn title(self) -> &'static str {
        let s = &velt_core::i18n::strings().ui_nav;
        match self {
            Self::Processes => s.tab_processes,
            Self::Performance => s.tab_performance,
            Self::Startup => s.tab_startup,
            Self::Users => s.tab_users,
            Self::Services => s.tab_services,
            Self::Hunter => s.tab_hunter,
            Self::MemoryCleaner => s.tab_memory,
            Self::Settings => s.tab_settings,
            #[cfg(feature = "plus")]
            Self::Kernel => {
                if velt_core::i18n::is_en() {
                    "Kernel"
                } else {
                    "内核"
                }
            }
        }
    }

    pub fn nav_index(self) -> usize {
        match self {
            Self::Processes => 0,
            Self::Performance => 1,
            Self::Startup => 2,
            Self::Users => 3,
            Self::Services => 4,
            Self::Hunter => 5,
            Self::MemoryCleaner => 6,
            Self::Settings => 7,
            #[cfg(feature = "plus")]
            Self::Kernel => 8,
        }
    }

    pub fn from_nav_index(idx: u8) -> Self {
        match idx {
            1 => Self::Performance,
            2 => Self::Startup,
            3 => Self::Users,
            4 => Self::Services,
            5 => Self::Hunter,
            6 => Self::MemoryCleaner,
            7 => Self::Settings,
            #[cfg(feature = "plus")]
            8 => Self::Kernel,
            _ => Self::Processes,
        }
    }

    pub(crate) fn startup_label(idx: u8) -> &'static str {
        let s = &velt_core::i18n::strings().ui_settings;
        match Self::from_nav_index(idx) {
            Self::Processes => s.default_tab_proc,
            Self::Performance => s.default_tab_perf,
            Self::Startup => s.default_tab_startup,
            Self::Users => s.default_tab_users,
            Self::Services => s.default_tab_svc,
            Self::Hunter => s.default_tab_hunter,
            Self::MemoryCleaner => s.default_tab_mem,
            Self::Settings => s.default_tab_settings,
            #[cfg(feature = "plus")]
            Self::Kernel => s.default_tab_kernel,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HunterMode {
    File,
    Port,
}

#[derive(Debug, Clone)]
pub struct HunterLockRow {
    pub pid: u32,
    pub create_time: i64,
    pub process_name: String,
    pub service_name: String,
    pub app_type: &'static str,
    pub is_suspended: bool,
    pub exe_path: String,
    pub matched_target: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerfMetric {
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
    Npu,
    History,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryMetric {
    Cpu,
    Memory,
    Disk,
    Network,
}

pub(crate) type HistoryCacheKey = (usize, u64, bool, HistoryMetric, Option<(u64, u64)>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryViewMode {
    System,
    Heatmap30d,
    ProcessWatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchMetric {
    Cpu,
    Memory,
    Gpu,
    Disk,
    Threads,
    Handles,
}

#[derive(Debug, Clone)]
pub(crate) enum UserFlatEntry {
    Session {
        idx: usize,
        expanded: bool,
    },
    ProcessGroup {
        session_id: u32,
        group_key: Arc<str>,
        name: String,
        icon_exe_path: Arc<str>,
        count: usize,
        expanded: bool,
        cpu_percent: f32,
        memory_bytes: u64,
        activity: UserProcessActivity,
    },
    Process {
        pid: u32,
        name: String,
        icon_exe_path: Arc<str>,
        cpu_percent: f32,
        memory_bytes: u64,
        activity: UserProcessActivity,
        in_group: bool,
    },
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct UserProcessActivity {
    gpu_status: velt_core::RateStatus,
    net_status: velt_core::RateStatus,
    disk: u64,
    net: u64,
    gpu: f32,
    rates_pending: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AffinityPreset {
    All,
    PCores,
    ECores,
}

/// Cached startup state; diagnostics are built on refresh, never during painting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutostartState {
    Enabled,
    Disabled,
    Unknown(String),
    Foreign,
    InvalidConfiguration,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate {
        latest_tag: String,
    },
    Available {
        latest_tag: String,
        html_url: String,
        download_url: Option<String>,
        sha256sums_url: Option<String>,
        summary: String,
        asset_size_bytes: Option<u64>,
        published_at: Option<String>,
        prerelease: Option<bool>,
        skipped: bool,
    },
    Downloading {
        latest_tag: String,
    },
    ReadyToRestart {
        latest_tag: String,
    },
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortKey {
    pub protocol: PortProtocol,
    pub local_addr: Arc<str>,
    pub local_port: u16,
    pub pid: u32,
}

impl PortKey {
    pub fn from_port(port: &ListeningPort) -> Self {
        Self {
            protocol: port.protocol,
            local_addr: Arc::<str>::from(port.local_addr.as_str()),
            local_port: port.local_port,
            pid: port.pid,
        }
    }

    pub fn matches(&self, port: &ListeningPort) -> bool {
        self.protocol == port.protocol
            && self.local_addr.as_ref() == port.local_addr.as_str()
            && self.local_port == port.local_port
            && self.pid == port.pid
    }
}

/// The exact scope presented to the user. Equality on the complete preview
/// prevents confirmation from being reused after a PID or membership change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessEndPreview {
    pub root: (u32, i64),
    pub name: String,
    pub tree: bool,
    pub members: Vec<(u32, i64)>,
    pub ports: Vec<PortKey>,
    pub source_port: Option<Arc<PortKey>>,
}

impl ProcessEndPreview {
    fn description(&self) -> String {
        let sm = &velt_core::i18n::strings().ui_modals;
        let mut text = format!(
            "PID {} · {} {} · {} {} · {} {}\n{}",
            self.root.0,
            sm.end_proc_meta_instance,
            self.root.1,
            self.members.len(),
            sm.end_proc_meta_procs,
            self.ports.len(),
            sm.end_proc_meta_ports,
            self.name
        );
        for port in &self.ports {
            let _ = write!(
                text,
                "\n{:?} {}:{} · PID {}",
                port.protocol, port.local_addr, port.local_port, port.pid
            );
        }
        text
    }
}

#[cfg(feature = "plus")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RunIdentityMode {
    #[default]
    Standard,
    Admin,
    System,
    TrustedInstaller,
}

mod ui_action;
pub use ui_action::{DoubleClickAction, UiAction};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum SessionReadState {
    #[default]
    Loading,
    Ready,
    Failed,
}

#[cfg(feature = "theme-neutral")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchProcessTarget {
    pub identity: (u32, i64),
    pub name: String,
}

#[derive(Debug, Clone)]
pub(crate) enum DeleteConfirmTarget {
    #[cfg(feature = "theme-neutral")]
    BatchProcess(Arc<[BatchProcessTarget]>),
    Process(Arc<ProcessEndPreview>),
    Logoff {
        session: UserSession,
    },
    Service {
        name: Arc<str>,
    },
    Startup {
        id: Arc<str>,
        name: Arc<str>,
        is_folder: bool,
    },
}

fn confirmation_matches(target: Option<&DeleteConfirmTarget>, action: &UiAction) -> bool {
    match (target, action) {
        #[cfg(feature = "theme-neutral")]
        (
            Some(DeleteConfirmTarget::BatchProcess(expected)),
            UiAction::ConfirmNeutralBatchEnd(requested),
        ) => Arc::ptr_eq(expected, requested),
        (Some(DeleteConfirmTarget::Process(expected)), UiAction::ConfirmEndProcess(requested)) => {
            expected == requested
        }
        (
            Some(DeleteConfirmTarget::Service { name }),
            UiAction::ConfirmDeleteService(confirmed),
        ) => name == confirmed,
        (
            Some(DeleteConfirmTarget::Startup { id, .. }),
            UiAction::ConfirmDeleteStartup(confirmed),
        ) => id == confirmed,
        (
            Some(DeleteConfirmTarget::Logoff { session }),
            UiAction::ConfirmLogoffSession(confirmed),
        ) => session.session_id == *confirmed,
        _ => false,
    }
}

#[derive(Debug, Clone)]
pub(crate) enum ContextTarget {
    ProcessHeader,
    Process {
        pid: u32,
        create_time: i64,
        has_children: bool,
        is_expanded: bool,
        is_suspended: bool,
        has_exe: bool,
        has_window: bool,
        is_watched: bool,
        is_explorer: bool,
    },
    Service {
        name: Arc<str>,
        running: bool,
    },
    Startup {
        id: Arc<str>,
        enabled: bool,
        has_cmd: bool,
        can_delete: bool,
    },
    UserSession {
        session_id: u32,
    },
    HunterPort {
        key: PortKey,
        create_time: Option<i64>,
        is_tcp: bool,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct ContextMenuItem {
    label: &'static str,
    hint: &'static str,
    enabled: bool,
    danger: bool,
    separator_before: bool,
    is_header: bool,
    action: UiAction,
    submenu: Vec<ContextMenuItem>,
}

impl ContextMenuItem {
    pub(crate) fn action(
        label: &'static str,
        hint: &'static str,
        enabled: bool,
        danger: bool,
        separator_before: bool,
        action: UiAction,
    ) -> Self {
        Self {
            label,
            hint,
            enabled,
            danger,
            separator_before,
            is_header: false,
            action,
            submenu: Vec::new(),
        }
    }

    pub(crate) fn submenu(
        label: &'static str,
        enabled: bool,
        separator_before: bool,
        submenu: Vec<ContextMenuItem>,
    ) -> Self {
        Self {
            label,
            hint: "",
            enabled,
            danger: false,
            separator_before,
            is_header: false,
            action: UiAction::None,
            submenu,
        }
    }

    pub(crate) fn header(label: &'static str, separator_before: bool) -> Self {
        Self {
            label,
            hint: "",
            enabled: false,
            danger: false,
            separator_before,
            is_header: true,
            action: UiAction::None,
            submenu: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ContextAnchor {
    ProcessHeader,
    ProcessPid(u32, i64),
    ServiceName(String),
    StartupId(String),
    UserSession(u32),
    HunterPort(PortKey),
}

#[derive(Debug, Default)]
pub(crate) struct ContextMenuState {
    open: bool,
    x: f32,
    y: f32,
    title: String,
    anchor: Option<ContextAnchor>,
    preferred_width: Option<f32>,
    items: Vec<ContextMenuItem>,
    active_submenu: Option<usize>,
    submenu_rect: Option<Rect>,
    submenu_scroll_y: f32,
    submenu_anchor: Option<(f32, f32)>,
}

fn submenu_hover_corridor(
    anchor: (f32, f32),
    previous: (f32, f32),
    current: (f32, f32),
    submenu: Rect,
) -> bool {
    let edge_x = if submenu.x > anchor.0 {
        submenu.x
    } else {
        submenu.x + submenu.w
    };
    let direction = (edge_x - anchor.0).signum();
    if (current.0 - previous.0) * direction <= 0.0 {
        return false;
    }
    let progress = (current.0 - anchor.0) / (edge_x - anchor.0);
    if !(0.0..=1.0).contains(&progress) {
        return false;
    }
    let top = anchor.1 + (submenu.y - 8.0 - anchor.1) * progress;
    let bottom = anchor.1 + (submenu.y + submenu.h + 8.0 - anchor.1) * progress;
    (top..=bottom).contains(&current.1)
}

impl ContextMenuState {
    pub(crate) fn item_height(item: &ContextMenuItem) -> f32 {
        if item.is_header {
            MENU_SUBHEADER_H
        } else {
            MENU_ITEM_H
        }
    }

    pub(crate) fn compute_items_height(items: &[ContextMenuItem]) -> f32 {
        items
            .iter()
            .map(|item| {
                let sep = if item.separator_before {
                    MENU_SEP_H
                } else {
                    0.0
                };
                sep + Self::item_height(item)
            })
            .sum()
    }

    pub(crate) fn compute_main_rect(
        &self,
        viewport_w: f32,
        viewport_h: f32,
        alpha: f32,
    ) -> (Rect, f32, f32) {
        let has_title = !self.title.is_empty();
        let header_h = if has_title { 28.0 } else { 0.0 };
        let full_h = MENU_PAD * 2.0 + header_h + Self::compute_items_height(&self.items);
        let max_h = (viewport_h - MENU_MARGIN * 2.0).max(120.0);
        let menu_h = full_h.min(max_h);
        let width = self
            .preferred_width
            .unwrap_or(MENU_W)
            .min((viewport_w - 2.0 * MENU_MARGIN).max(1.0));
        let max_x = (viewport_w - width - MENU_MARGIN).max(MENU_MARGIN);
        let mx = if self.x + width + MENU_MARGIN > viewport_w {
            (self.x - width).max(MENU_MARGIN)
        } else {
            self.x.max(MENU_MARGIN)
        }
        .min(max_x)
        .round();
        let max_y = (viewport_h - menu_h - MENU_MARGIN).max(MENU_MARGIN);
        let base_y = if self.y + menu_h + MENU_MARGIN > viewport_h {
            (self.y - menu_h).max(MENU_MARGIN)
        } else {
            self.y.max(MENU_MARGIN)
        }
        .min(max_y);
        let my = (base_y + (1.0 - alpha) * 4.0).round();
        let items_top_y = if has_title { my + 32.0 } else { my + MENU_PAD };
        (Rect::new(mx, my, width, menu_h), items_top_y, full_h)
    }

    pub(crate) fn compute_submenu_rect(
        main_r: Rect,
        parent_r: Rect,
        sub_items: &[ContextMenuItem],
        viewport_w: f32,
        viewport_h: f32,
    ) -> (Rect, f32) {
        let full_h = MENU_PAD * 2.0 + Self::compute_items_height(sub_items);
        let max_h = (viewport_h - MENU_MARGIN * 2.0).max(120.0);
        let sub_h = full_h.min(max_h);
        let right_x = main_r.x + main_r.w + SUBMENU_GAP;
        let max_x = (viewport_w - SUBMENU_W - MENU_MARGIN).max(MENU_MARGIN);
        let sub_x = if right_x + SUBMENU_W + MENU_MARGIN <= viewport_w {
            right_x
        } else {
            (main_r.x - SUBMENU_W - SUBMENU_GAP).max(MENU_MARGIN)
        }
        .min(max_x)
        .round();
        let max_y = (viewport_h - sub_h - MENU_MARGIN).max(MENU_MARGIN);
        let sub_y = (parent_r.y - MENU_PAD).min(max_y).max(MENU_MARGIN).round();
        (Rect::new(sub_x, sub_y, SUBMENU_W, sub_h), full_h)
    }

    pub(crate) fn parent_item_rect(
        &self,
        idx: usize,
        viewport_w: f32,
        viewport_h: f32,
        scroll: f32,
        alpha: f32,
    ) -> Option<Rect> {
        let (main_r, mut iy, _) = self.compute_main_rect(viewport_w, viewport_h, alpha);
        iy -= scroll;
        for (i, item) in self.items.iter().enumerate() {
            if item.separator_before {
                iy += MENU_SEP_H;
            }
            let ih = Self::item_height(item);
            let ir = Rect::new(main_r.x + 5.0, iy, main_r.w - 10.0, ih);
            if i == idx {
                return Some(ir);
            }
            iy += ih;
        }
        None
    }
}

pub(crate) struct TextInputSpec<'a> {
    pub rect: Rect,
    /// Component slot that owns caret/selection state for this input.
    pub input: InputSlot,
    pub text: &'a str,
    pub placeholder: &'a str,
    pub font: FontStyle,
    pub radius: f32,
    pub bg: D2D1_COLOR_F,
    pub border: D2D1_COLOR_F,
    pub pad_left: f32,
    pub pad_right: f32,
    pub focused: bool,
    pub alpha: f32,
    pub focus_action: Option<UiAction>,
    pub clear_action: Option<(UiAction, widgets::CloseBtnStyle, bool)>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct TextInputLayout {
    pub hit_rect: Rect,
    pub text_x: f32,
    pub text_w: f32,
    pub style: FontStyle,
}

impl TextInputLayout {
    pub(crate) const EMPTY: Self = Self {
        hit_rect: Rect::new(0.0, 0.0, 0.0, 0.0),
        text_x: 0.0,
        text_w: 0.0,
        style: FontStyle::Small,
    };
}

#[derive(Debug, Clone)]
pub(crate) struct HitRegion {
    rect: Rect,
    action: UiAction,
}

#[derive(Debug, Clone)]
pub(crate) struct DoubleClickRegion {
    rect: Rect,
    action: DoubleClickAction,
}

#[derive(Debug, Clone)]
pub(crate) struct RClickRegion {
    rect: Rect,
    title: Range<usize>,
    target: ContextTarget,
}

#[cfg(feature = "plus")]
pub(crate) type SelectedPrivileges = (u32, i64, Vec<(Arc<str>, bool)>);
pub(crate) type MetricCards = ([(PerfMetric, &'static str, String, String); 7], usize);
pub(crate) type MetricText = (String, String, f32, [(&'static str, String); 4]);
/// The footer and the keyboard handler share this decision. A highlighted
/// example is never an implicit request to run a command.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum PaletteEnter {
    #[default]
    Idle,
    Incomplete(&'static str),
    Fill,
    Submit(&'static str),
}

#[derive(Default)]
pub(crate) struct PaletteCache {
    revision: Option<u64>,
    input: String,
    elevated: bool,
    rows: Arc<[(String, String, String)]>,
    enter: PaletteEnter,
}

/// Top-level Direct2D UI controller managing tabs, hit-testing, scroll state, and overlays.
pub struct VeltUi {
    pub(crate) perf_text_key: Option<(u64, PerfMetric, bool, usize, u64, ByteUnit)>,
    pub(crate) perf_cards: Option<MetricCards>,
    pub(crate) process_time_key: Option<(i64, u64)>,
    pub(crate) process_time_text: String,
    pub(crate) palette_cache: RefCell<PaletteCache>,
    pub(crate) palette_glider: motion::Selection,
    pub(crate) perf_text: Option<MetricText>,
    pub(crate) kpi_key: Option<(u64, ByteUnit)>,
    pub(crate) kpi_text: [(String, String); 5],
    pub theme: Theme,
    #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
    pub(crate) fluent: themes::fluent::state::FluentState,
    #[cfg(feature = "theme-neutral")]
    pub(crate) neutral: themes::neutral::state::NeutralState,
    #[cfg(feature = "theme-switcher")]
    pub(crate) theme_switch: Option<themes::curtain::ThemeTransition>,
    pub active_tab: ActiveTab,
    pub sample_failure: Option<std::sync::Arc<str>>,
    pub page_read_failed: bool,
    pub page_generation: u64,
    pub active_metric: PerfMetric,
    pub cpu_grid_mode: bool,
    pub(crate) perf_compact: bool,
    pub(crate) perf_chart_rect: Rect,
    pub(crate) cpu_grid: tabs::performance::CpuGrid,
    pub disk_smart_view: bool,
    pub disk_smart_loading: bool,
    pub disk_smart_health: Vec<DiskSmartHealth>,
    pub focused_input: FocusedInput,
    /// Independent caret/selection/drag component state per input slot.
    pub(crate) text_inputs: TextInputManager,
    pub(crate) text_input_layouts: [TextInputLayout; InputSlot::COUNT],
    pub(crate) text_input_overflow: [Cell<f32>; InputSlot::COUNT],
    pub caret_visible: bool,
    pub list_scroll: ScrollState,
    memory_scroll_width: Option<motion::Tween>,
    pub(crate) process_hscroll: components::scroll::HorizontalScroll,
    pub(crate) watch_hscroll: components::scroll::HorizontalScroll,
    pub(crate) perf_nav_scroll: ScrollState,
    pub hover_pos: (f32, f32),
    pub mouse_down: bool,
    pub width: f32,
    pub is_maximized: bool,
    pub height: f32,
    pub status_toast: Option<String>,
    toast_details: Option<String>,
    toast_source: Option<ui_feedback::ReadSource>,
    overlay: overlay_navigation::OverlayNavigation,
    ax_feed: Option<Arc<accessibility::Feed>>,
    pending_alerts: VecDeque<ui_feedback::PendingNotice>,
    toast_target: Option<(velt_core::ProcessKey, velt_state::AnomalyKind)>,
    anomaly_hover_text: String,
    pub selected_detail: Option<ProcessDetail>,
    pub detail_loading: bool,
    pub detail_notice: Option<&'static str>,
    pub handles_notice: Option<&'static str>,
    pub selected_env: Option<ProcessEnvInfo>,
    pub selected_working_directory: Option<(velt_core::ProcessKey, velt_core::WorkingDirectory)>,
    pub selected_trust: Option<(u32, TrustReport)>,
    #[cfg(feature = "plus")]
    pub plus: PlusUiState,
    #[cfg(feature = "plus")]
    pub selected_protection: Option<(u32, i64, velt_core::plus::ProcessProtectionInfo)>,
    #[cfg(feature = "plus")]
    pub protection_cache: HashMap<(u32, i64), velt_core::plus::ProcessProtectionInfo>,
    #[cfg(feature = "plus")]
    pub selected_privileges: Option<SelectedPrivileges>,
    pub wait_chain_modal: Option<WaitChainReport>,
    pub close_modal_open: bool,
    pub close_modal_remember: bool,
    pub onboarding_open: bool,
    pub onboarding_step: u8,
    pub selected_threads: Vec<ThreadInfo>,
    pub selected_handles: Vec<ProcessHandleItem>,
    pub selected_modules: Vec<ModuleInfo>,
    pub startups: Vec<StartupItem>,
    pub(crate) startup_id_keys: Vec<Arc<str>>,
    pub services: Vec<ServiceInfo>,
    pub(crate) service_name_keys: Vec<Arc<str>>,
    pub(crate) service_starts: Vec<(Arc<str>, Arc<std::sync::atomic::AtomicBool>)>,
    pub(crate) service_start_marks: Vec<(Arc<str>, motion::Tween)>,
    service_progress_visible: std::cell::Cell<bool>,
    service_progress_epoch: std::cell::Cell<Option<Instant>>,
    pub(crate) port_addr_cache: Vec<Arc<str>>,
    pub sessions: Vec<UserSession>,
    pub(crate) session_read_state: SessionReadState,
    pub(crate) own_session_id: Option<u32>,
    pub ifeo_enabled: bool,
    pub ifeo_state_known: bool,
    pub is_elevated: bool,
    pub close_behavior: CloseBehavior,
    pub esc_closes_window: bool,
    pub toggle_window_hotkey: Option<velt_core::HotkeyConfig>,
    pub toggle_pill_hotkey: Option<velt_core::HotkeyConfig>,
    pub memory_clean_hotkey: Option<velt_core::HotkeyConfig>,
    pub hunter_hotkey: Option<velt_core::HotkeyConfig>,
    pub hotkey_recording: bool,
    pub hotkey_recording_slot: Option<u8>,
    pub hotkey_error: Option<&'static str>,
    pub settings_warning: Option<&'static str>,
    pub settings_search: String,
    pub pill_preview_dark: bool,
    pub floating_pill_enabled: bool,
    pub floating_pill_metrics: velt_core::MonitorMetrics,
    pub floating_pill_style: u8,
    pub floating_pill_surface: velt_core::PillSurface,
    pub floating_pill_opacity: u8,
    pub floating_pill_show_bars: bool,
    pub floating_pill_dblclick: velt_core::PillDoubleClickAction,
    pub floating_pill_locked: bool,
    pub floating_pill_snap_edge: bool,
    pub floating_pill_auto_hide_fullscreen: bool,
    pub pill_click_through: bool,
    pub taskbar_display_enabled: bool,
    pub taskbar_display_metrics: velt_core::MonitorMetrics,
    pub taskbar_layout_mode: velt_core::TaskbarLayoutMode,
    pub taskbar_font_scale_pct: u8,
    pub taskbar_display_side: u8,
    pub taskbar_display_monitor: u8,
    pub taskbar_monitor_count: u8,
    pub taskbar_show_tray_preview: bool,
    pub taskbar_display_auto_hide_fullscreen: bool,
    pub widget_net_speed_order: velt_core::NetSpeedOrder,
    pub widget_metric_order: velt_core::WidgetMetricOrder,
    pub widget_density: velt_core::WidgetDensity,
    pub widget_show_labels: bool,
    pub cpu_alert_threshold: u8,
    pub mem_alert_threshold: u8,
    pub fullscreen_throttle_sampling: bool,
    pub fullscreen_silence_alerts: bool,
    pub launch_at_startup: AutostartState,
    pub elevated_autostart: AutostartState,
    pub always_on_top: bool,
    pub trim_on_tray_hide: bool,
    pub default_tab: u8,
    pub tray_icon_style: velt_core::TrayIconStyle,
    pub theme_follow_system: bool,
    pub accent_color: AccentColor,
    pub custom_accent_hex: Option<u32>,
    pub custom_accent_input: String,
    pub settings_category: usize,
    pub(crate) permission_status_rect: Option<Rect>,
    pub(crate) permission_focus: Option<UiAction>,
    pub default_run_as_admin: bool,
    pub default_permission_pending: bool,
    #[cfg(test)]
    pub(crate) settings_row_bounds: std::cell::RefCell<Vec<Rect>>,
    pub(crate) settings_reveal_rules: bool,
    pub row_density: u8,
    pub font_scale_pct: u8,
    pub language: velt_core::i18n::Language,
    pub sample_interval_ms: u64,
    pub cpu_use_utility: bool,
    pub mem_clean_deep: bool,
    pub mem_targets: MemoryCleanTargets,
    pub memory_overview: MemoryOverview,
    pub mem_clean_logs: Vec<MemoryCleanLogEntry>,
    pub mem_session_freed_bytes: u64,
    pub mem_last_freed_bytes: Option<u64>,
    pub last_mem_clean_summary: Option<String>,
    pub auto_clean_mem_threshold: Option<u8>,
    pub auto_clean_interval_mins: Option<u16>,
    pub history_points: Arc<[HistoryPoint]>,
    pub(crate) history_cache_key: Option<HistoryCacheKey>,
    pub(crate) history_revision: u64,
    pub(crate) history_start: usize,
    pub(crate) history_end: usize,
    pub(crate) history_summary: velt_core::HistorySummary,
    pub(crate) history_cpu: Vec<f32>,
    pub(crate) history_x: Vec<f32>,
    pub(crate) history_breaks: Vec<bool>,
    pub(crate) history_display_range: Option<(u64, u64)>,
    pub(crate) history_max: f32,
    #[cfg(test)]
    pub(crate) history_chart_bottom_y: f32,
    #[cfg(test)]
    pub(crate) history_stats_top_y: f32,
    #[cfg(test)]
    pub(crate) history_stats_bottom_y: f32,
    #[cfg(test)]
    pub(crate) history_top_row_y: f32,
    #[cfg(test)]
    pub(crate) history_top_rects: [Rect; 5],
    pub(crate) history_point_key: Option<(u64, usize)>,
    pub history_plot: Rect,
    pub history_window_7d: bool,
    pub history_metric: HistoryMetric,
    pub history_view_mode: HistoryViewMode,
    pub history_zoom_range: Option<(u64, u64)>,
    pub history_pinned_idx: Option<usize>,
    pub(crate) heatmap_cache_key: Option<(usize, u64, i64)>,
    pub(crate) heatmap_data: velt_state::HourlyHeatmap30d,
    pub(crate) heatmap_anomalies: Vec<velt_state::HistoryAnomalyEvent>,
    pub watch_selected_prog: usize,
    pub watch_selected_run: usize,
    pub watch_compare_run: Option<usize>,
    pub watch_metric: WatchMetric,
    pub(crate) watch_series: Vec<f32>,
    pub(crate) watch_program_key: Arc<str>,
    pub(crate) watch_run_times: Vec<String>,
    pub(crate) watch_cache_key: Option<(u64, u32, i64, WatchMetric, u64)>,
    pub(crate) watch_revision: u64,
    pub auto_check_update: bool,
    pub auto_update: bool,
    pub last_update_check: Option<u64>,
    pub update_status: UpdateStatus,
    pub update_popup_visible: bool,
    pub col_menu_open: bool,
    pub(crate) col_menu_anchor: Rect,
    pub show_col_status: bool,
    pub show_col_gpu: bool,
    pub show_col_disk: bool,
    pub show_col_net: bool,
    pub show_col_threads: bool,
    pub col_picker_open: bool,
    pub proc_extra_cols: u32,
    pub drawer_width: f32,
    pub run_modal_open: bool,
    pub restart_explorer_modal_open: bool,
    pub run_input: String,
    pub run_as_admin: bool,
    #[cfg(feature = "plus")]
    pub run_identity: RunIdentityMode,
    pub palette_open: bool,
    pub palette_input: String,
    pub palette_selected: usize,
    pub rules: Vec<WatchdogRule>,
    pub rule_input: String,
    pub rule_memory_input: String,
    pub rule_action_idx: usize,
    pub leak_detection_enabled: bool,
    pub leak_ignored_processes: Vec<String>,
    pub hover_pause_sort: bool,
    pub byte_unit: ByteUnit,
    pub(crate) hover_sort_paused: bool,
    pub(crate) delete_confirm: Option<DeleteConfirmTarget>,
    pub hunter_mode: HunterMode,
    pub hunter_file_input: String,
    pub hunter_queried_path: Option<String>,
    pub hunter_query_pending: bool,
    pub hunter_selected_summary: Option<String>,
    pub hunter_lockers: Vec<HunterLockRow>,
    pub hunter_error: Option<String>,
    pub hunter_port_input: String,
    pub icon_cache: IconCache,
    pub(crate) painter: Painter,
    pub(crate) fmt_buf: String,
    pub(crate) label_buf: String,
    pub(crate) context_titles: String,
    pub(crate) hit_regions: Vec<HitRegion>,
    pub(crate) dbl_regions: Vec<DoubleClickRegion>,
    pub(crate) rclick_regions: Vec<RClickRegion>,
    pub(crate) text_input_rects: Vec<Rect>,
    pub(crate) pending_icons: Vec<String>,
    pub(crate) pending_icon_set: HashSet<String>,
    pub(crate) icon_key: String,
    pub(crate) proc_cache_key:
        Option<(u64, ViewMode, ProcessFilter, SortColumn, bool, bool, String)>,
    pub(crate) proc_expanded_groups: HashSet<String>,
    pub(crate) proc_collapsed_nodes: HashSet<(u32, i64)>,
    pub(crate) proc_collapsed_categories: [bool; 3],
    pub(crate) proc_leak_filter: bool,
    proc_anomaly_timestamp: u64,
    pub(crate) cached_proc_items: Vec<ProcessListItem>,
    pub(crate) process_motion: process_motion::ProcessTableMotion,
    pub(crate) port_cache_key: Option<(u64, String, PortProtoFilter, PortStateFilter)>,
    pub(crate) cached_ports: Vec<usize>,
    pub(crate) port_proto_filter: PortProtoFilter,
    pub(crate) port_state_filter: PortStateFilter,
    pub(crate) port_group_by_app: bool,
    pub(crate) expanded_port_groups: HashSet<String>,
    pub(crate) port_display_cache_key:
        Option<(u64, String, PortProtoFilter, PortStateFilter, bool)>,
    pub(crate) cached_port_items: Vec<PortDisplayItem>,
    pub(crate) cached_port_keys: Vec<Option<Arc<PortKey>>>,
    pub(crate) cached_port_matched_count: usize,
    pub(crate) port_group_keys: Vec<Arc<str>>,
    pub(crate) subbar_counts_key: Option<u64>,
    pub(crate) cached_subbar_counts: (bool, usize, usize, usize, usize, usize),
    pub service_filter: u8,
    pub(crate) svc_cache_key: Option<(usize, u8, String)>,
    pub(crate) cached_svc_indices: Vec<usize>,
    pub(crate) cached_svc_running: usize,
    pub(crate) cached_svc_stopped: usize,
    pub(crate) cached_svc_missed: usize,
    pub(crate) svc_tab_glider_x: Option<f32>,
    pub(crate) svc_tab_glider_w: Option<f32>,
    pub(crate) svc_tab_glider_target: (f32, f32),
    pub(crate) startup_exes: Vec<String>,
    pub(crate) startup_enabled: usize,
    pub(crate) process_indices: HashMap<u32, usize>,
    pub(crate) process_index_rev: u64,
    pub(crate) user_cache_key: Option<(u64, usize, String)>,
    pub(crate) cached_users: Vec<UserSessionRow>,
    pub(crate) users_initial_expansion_done: bool,
    pub expanded_sessions: HashSet<u32>,
    pub expanded_user_groups: HashSet<(u32, Arc<str>)>,
    pub users_expanded_rev: u64,
    pub(crate) users_flat_key: Option<(u64, usize, u64, String)>,
    pub(crate) users_flat_rows: Vec<UserFlatEntry>,
    pub(crate) users_row_geometry: Vec<tabs::user_tree::RowGeometry>,
    pub(crate) users_motion: tabs::user_tree::UserTreeMotion,
    pub selected_cpu_core: usize,
    pub anomaly_banner_dismissed_count: usize,
    pub(crate) layout_cache_key: Option<(u32, u32)>,
    shell_layout: ShellLayout,
    pub(crate) cached_shell_layout: (Rect, Rect, Rect),
    pub(crate) last_hover_action: UiAction,
    title_tooltip: Option<title_tooltip::TitleTooltip>,
    pub(crate) last_hover_row: Option<isize>,
    pub(crate) selected_row_key: Option<(u64, Option<(u32, i64)>)>,
    pub(crate) selected_row_index: Option<usize>,
    pub(crate) header_rect: Rect,
    pub(crate) search_rect: Rect,
    pub(crate) search_text_rect: Rect,
    #[cfg(test)]
    pub(crate) header_control_rects: Vec<Rect>,
    #[cfg(test)]
    pub(crate) sidebar_nav_rects: Vec<(ActiveTab, Rect, Rect)>,
    #[cfg(test)]
    pub(crate) net_stats_bottom_y: f32,
    #[cfg(test)]
    pub(crate) net_adapter_panel_y: f32,
    pub(crate) col_widths: [[Option<f32>; 8]; 5],
    pub(crate) col_dividers: Vec<ColDivider>,
    pub(crate) drawer_edge_x: Option<(f32, f32, f32)>,
    pub(crate) drawer_panel_rect: Rect,
    pub(crate) resize_drag: Option<ResizeDrag>,
    pub(crate) metric_order_card: Option<MetricOrderCardLayout>,
    pub(crate) metric_order_drag: Option<MetricOrderDragState>,
    pub(crate) drawer_scroll: ScrollState,
    pub(crate) context_menu: ContextMenuState,
    pub(crate) context_menu_scroll: f32,
    pub window_focused: bool,
    pub window_spy_active: bool,
    pub(crate) active_ime_pos: Cell<Option<(f32, f32)>>,
    pub history_hover_idx: Option<usize>,
    pub drawer_open: bool,
    pub(crate) drawer_progress: f32,
    pub(crate) inspector_trend: tabs::processes::InspectorTrend,
    pub(crate) dock_progress: f32,
    pub(crate) modal_progress: f32,
    pub(crate) palette_progress: f32,
    pub(crate) menu_progress: f32,
    pub(crate) toast_alpha: f32,
    pub(crate) toast_clock: motion::ToastClock,
    pub(crate) toast_rect: Option<Rect>,
    toast_is_alert: bool,
    toast_tone: ToastTone,
    pub(crate) nav_indicator_y: Option<f32>,
    pub(crate) paper_mark: motion::PaperMark,
    pub(crate) gliders: motion::Gliders,
    pub(crate) settings_enter: f32,
    pub(crate) nav_glider_x: Option<f32>,
    pub(crate) nav_glider_w: Option<f32>,
    pub(crate) nav_glider_target: (f32, f32),
    pub(crate) perf_glider_x: Option<f32>,
    pub(crate) perf_glider_w: Option<f32>,
    pub(crate) perf_glider_target: (f32, f32),
    pub(crate) settings_glider_index: Option<f32>,
    pub(crate) hero_metric_idx: usize,
    pub(crate) metric_glider_index: Option<f32>,
    pub(crate) horizon_curr: [f32; 60],
    pub(crate) horizon_target: [f32; 60],
    pub(crate) horizon_initialized: bool,
    pub(crate) horizon_morph_rev: u64,
    pub(crate) rolling_figs: [RollingNumber; 12],
    pub(crate) headline_swap: HeadlineSwap,
    pub(crate) cleaning: memory_motion::MemoryMotion,
    pub(crate) proc_expand_anim: Option<table_disclosure::ProcessDisclosure>,
    pub(crate) port_expand_anim: Option<table_disclosure::PortDisclosure>,
    pub(crate) metric_stage_rect: Rect,
    pub(crate) filter_underline_x: Option<f32>,
    pub(crate) filter_underline_w: Option<f32>,
    pub(crate) filter_underline_target: (f32, f32),
    pub(crate) anim_mem_comp: [f32; 3],
    pub(crate) mem_comp_targets: [f32; 3],
    pub(crate) mem_comp_initialized: bool,
    pub(crate) mem_comp_rect: Rect,
    pub(crate) anim_core_vals: Vec<f32>,
    pub(crate) core_vals_targets: Vec<f32>,
    pub(crate) anim_perf_user_bars: [f32; 6],
    pub(crate) perf_user_bar_targets: [f32; 6],
    pub(crate) perf_user_bars_initialized: bool,
    pub(crate) perf_body_anim: f32,
    pub(crate) last_perf_metric: PerfMetric,
    pub(crate) anim_gpu_vram: f32,
    pub(crate) gpu_vram_target: f32,
    pub(crate) gpu_vram_initialized: bool,
    pub(crate) heatmap_cells: Vec<Rect>,
    pub(crate) switch_anims: HashMap<u64, SwitchAnimState>,
    pub(crate) switch_anim_gen: u64,
    pub(crate) segments: HashMap<std::mem::Discriminant<UiAction>, motion::Selection>,
    pub(crate) tab_fade: f32,
    pub(crate) last_tick: Option<Instant>,
    pub(crate) motion_enabled: bool,
    #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
    pub(crate) page_motion: Option<motion::Tween>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RollingNumber {
    /// Right-aligned per-character current odometer positions (0.0..=9.0).
    pub cur: [f32; 16],
    /// Only the previous and next sampled glyphs take part in the transition.
    pub from: [f32; 16],
    /// Right-aligned per-character target odometer positions (0.0..=9.0).
    pub target: [f32; 16],
    /// Whether slot `r` (counted from right) currently holds an ASCII digit.
    pub is_digit: [bool; 16],
    pub initialized: bool,
}

impl Default for RollingNumber {
    fn default() -> Self {
        Self {
            cur: [0.0; 16],
            from: [0.0; 16],
            target: [0.0; 16],
            is_digit: [false; 16],
            initialized: false,
        }
    }
}

impl RollingNumber {
    /// Update right-aligned per-digit odometer targets (zero heap allocation).
    pub(crate) fn update(&mut self, text: &str) {
        let char_count = text.chars().count().min(16);
        let mut next_is_digit = [false; 16];
        for (i, ch) in text.chars().take(16).enumerate() {
            let r = char_count - 1 - i;
            if ch.is_ascii_digit() {
                let d = (ch as u8 - b'0') as f32;
                next_is_digit[r] = true;
                if !self.initialized || !self.is_digit[r] {
                    self.from[r] = d;
                    self.cur[r] = d;
                    self.target[r] = d;
                } else if self.target[r] != d {
                    self.from[r] = self.target[r];
                    self.cur[r] = self.from[r];
                    self.target[r] = d;
                }
            }
        }
        self.is_digit = next_is_digit;
        self.initialized = true;
    }

    pub(crate) fn step(&mut self, decay: f32) -> bool {
        let mut changed = false;
        for r in 0..16 {
            if self.is_digit[r] {
                let diff = self.target[r] - self.cur[r];
                if diff.abs() > 0.003 {
                    self.cur[r] += diff * decay;
                    if (self.target[r] - self.cur[r]).abs() <= 0.003 {
                        self.cur[r] = self.target[r];
                    }
                    changed = true;
                } else {
                    self.cur[r] = self.target[r];
                }
            }
        }
        changed
    }

    pub(crate) fn is_animating(&self) -> bool {
        for r in 0..16 {
            if self.is_digit[r] && (self.target[r] - self.cur[r]).abs() > 0.003 {
                return true;
            }
        }
        false
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HeadlineSwap {
    pub instance: Option<(u32, i64)>,
    pub progress: f32,
}
impl Default for HeadlineSwap {
    fn default() -> Self {
        Self {
            instance: None,
            progress: 1.,
        }
    }
}
impl HeadlineSwap {
    fn update(&mut self, instance: (u32, i64), animate: bool) {
        if self.instance != Some(instance) {
            self.progress = if animate && self.instance.is_some() {
                0.
            } else {
                1.
            };
            self.instance = Some(instance);
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct SwitchAnimState {
    pub pos: f32,
    pub tween: motion::Tween,
    pub last_gen: u64,
}

fn switch_anim_key(action: &UiAction) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::mem::discriminant(action).hash(&mut hasher);
    match action {
        UiAction::ToggleStartup(id) => id.hash(&mut hasher),
        UiAction::ToggleRule(idx) | UiAction::ToggleMemTarget(idx) => idx.hash(&mut hasher),
        _ => {}
    }
    hasher.finish()
}

pub(crate) const SIDEBAR_W: f32 = 0.0;
pub(crate) const HEADER_H: f32 = 48.0;
pub(crate) const PAGE_HEADER_H: f32 = 102.0;
pub(crate) const SUBBAR_H: f32 = 40.0;
pub(crate) const DRAWER_W: f32 = 380.0;

#[inline]
pub(crate) fn safe_clamp(val: f32, lo: f32, hi: f32) -> f32 {
    if hi <= lo { lo } else { val.clamp(lo, hi) }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ColSide {
    col_idx: usize,
    default_w: f32,
    min_w: f32,
    max_w: f32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ColSideDrag {
    col_idx: usize,
    start_w: f32,
    min_w: f32,
    max_w: f32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ColDivider {
    x: f32,
    y0: f32,
    y1: f32,
    table_id: u8,
    left: Option<ColSide>,
    right: Option<ColSide>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum ResizeDrag {
    Column {
        table_id: u8,
        start_x: f32,
        left: Option<ColSideDrag>,
        right: Option<ColSideDrag>,
    },
    Drawer {
        start_x: f32,
        start_w: f32,
    },
}

/// Cached layout of the currently rendered Settings metric-order card (zero heap allocations).
#[derive(Debug, Clone, Copy)]
pub(crate) struct MetricOrderCardLayout {
    pub card: Rect,
    pub row_h: f32,
    pub is_taskbar: bool,
    pub row_count: usize,
    pub metrics: [velt_core::WidgetMetric; velt_core::WIDGET_METRIC_COUNT],
    pub checkbox_x: f32,
    pub checkbox_w: f32,
    pub grip_end_x: f32,
}

/// Active or armed drag-to-reorder state for the Settings metric-order editor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MetricOrderDragState {
    pub metric: velt_core::WidgetMetric,
    pub is_taskbar: bool,
    pub start_y: f32,
    pub current_y: f32,
    pub pointer_offset_y: f32,
    pub origin_vis_idx: usize,
    pub target_insert_idx: usize,
    pub card_y: f32,
    pub row_h: f32,
    pub row_count: usize,
    pub active: bool,
    pub started_on_grip: bool,
}

const METRIC_DRAG_DEADZONE_PX: f32 = 4.0;
pub(crate) const MENU_W: f32 = 216.0;
pub(crate) const SUBMENU_W: f32 = 224.0;
pub(crate) const MENU_ITEM_H: f32 = 30.0;
pub(crate) const MENU_SUBHEADER_H: f32 = 22.0;
const MENU_SEP_H: f32 = 7.0;
const MENU_PAD: f32 = 6.0;
const MENU_MARGIN: f32 = 8.0;
const SUBMENU_GAP: f32 = 4.0;

/// True when built with the multi-theme system (`theme-switcher`, i.e. the
/// `theme-all` / Velt+ edition). Single-theme builds are plain Velt.
pub const fn edition_is_plus() -> bool {
    cfg!(feature = "plus")
}

impl VeltUi {
    fn target_nav_indicator_y(&self) -> f32 {
        shell_layout::SidebarNav::new(self.height)
            .button(self.active_tab.nav_index())
            .y
            + 7.5
    }

    fn process_motion_blocks_at(&self, x: f32, y: f32) -> bool {
        self.active_tab == ActiveTab::Processes
            && self.process_motion.is_reordering()
            && self.list_scroll.viewport.contains(x, y)
            && !self.any_overlay_open()
    }

    pub fn hit_test(&self, x: f32, y: f32) -> UiAction {
        if self.process_motion_blocks_at(x, y) && !self.toast_rect.is_some_and(|r| r.contains(x, y))
        {
            return UiAction::None;
        }
        for region in self.hit_regions.iter().rev() {
            if region.rect.contains(x, y) {
                // Mouse-down starts a resize here, not a sort. Keep hover and
                // accessibility hit testing consistent with the actual action.
                if matches!(region.action, UiAction::SortBy(_)) && self.is_resize_hover(x, y) {
                    return UiAction::None;
                }
                return region.action.clone();
            }
        }
        UiAction::None
    }

    pub fn double_click_at(&self, x: f32, y: f32) -> Option<DoubleClickAction> {
        if self.any_overlay_open() || self.col_menu_open || self.process_motion_blocks_at(x, y) {
            return None;
        }
        #[cfg(feature = "theme-neutral")]
        if self.is_neutral()
            && matches!(
                self.hit_test(x, y),
                UiAction::NeutralToggleChecked(..) | UiAction::NeutralSetAllChecked(_)
            )
        {
            return None;
        }
        for region in self.dbl_regions.iter().rev() {
            if region.rect.contains(x, y) {
                return Some(region.action.clone());
            }
        }
        None
    }

    pub fn is_drag_region(&self, x: f32, y: f32) -> bool {
        if self.palette_open || self.run_modal_open || self.context_menu.open {
            return false;
        }
        if !self.header_rect.contains(x, y) && !(x < SIDEBAR_W && y < HEADER_H) {
            return false;
        }
        self.hit_test(x, y) == UiAction::None
    }

    fn compute_shell_layout(&mut self) -> (Rect, Rect, Rect) {
        let key = (self.width.round() as u32, self.height.round() as u32);
        if self.layout_cache_key == Some(key) {
            return self.cached_shell_layout;
        }
        self.cached_shell_layout = if self.perf_compact {
            (
                Rect::default(),
                Rect::new(0.0, 0.0, self.width, HEADER_H),
                Rect::new(0.0, HEADER_H, self.width, (self.height - HEADER_H).max(0.0)),
            )
        } else {
            self.shell_layout.compute(self.width, self.height)
        };
        self.layout_cache_key = Some(key);
        self.cached_shell_layout
    }

    pub(crate) fn draw_velt_four_bar_badge(&self, r: Rect) {
        let t = self.theme;
        let radius = (r.w * 0.25).clamp(6.0, 12.0);
        self.painter.fill_rounded_rect(r, radius, &t.subtle);
        self.painter.stroke_rounded_rect(r, radius, 1.0, &t.border);
        let bar_w = (r.w * 0.085).clamp(2.4, 3.6);
        let gap = (r.w * 0.09).clamp(2.6, 4.0);
        let total_w = bar_w * 4.0 + gap * 3.0;
        let start_x = r.x + (r.w - total_w) * 0.5;
        let cy = r.y + r.h * 0.5;
        let heights = [0.24_f32, 0.52, 0.38, 0.20];
        for (idx, h_ratio) in heights.into_iter().enumerate() {
            let bh = (r.h * h_ratio).max(bar_w);
            let bx = start_x + idx as f32 * (bar_w + gap);
            let br = Rect::new(bx, cy - bh * 0.5, bar_w, bh);
            self.painter.fill_rounded_rect(br, bar_w * 0.5, &t.text_1);
        }
    }

    pub(crate) fn draw_download_icon(&self, x: f32, cy: f32, color: &D2D1_COLOR_F) {
        self.painter
            .draw_line(x + 5.0, cy - 4.5, x + 5.0, cy + 2.0, 1.3, color);
        self.painter
            .draw_line(x + 2.4, cy - 0.5, x + 5.0, cy + 2.2, 1.3, color);
        self.painter
            .draw_line(x + 7.6, cy - 0.5, x + 5.0, cy + 2.2, 1.3, color);
        self.painter
            .draw_line(x + 1.5, cy + 4.3, x + 8.5, cy + 4.3, 1.3, color);
    }

    pub(crate) fn draw_doc_icon(&self, x: f32, cy: f32, color: &D2D1_COLOR_F) {
        let doc = Rect::new(x + 1.5, cy - 5.0, 7.6, 10.0);
        self.painter.stroke_rounded_rect(doc, 1.6, 1.15, color);
        self.painter
            .draw_line(x + 3.2, cy - 2.0, x + 7.4, cy - 2.0, 1.0, color);
        self.painter
            .draw_line(x + 3.2, cy + 0.5, x + 7.4, cy + 0.5, 1.0, color);
        self.painter
            .draw_line(x + 3.2, cy + 3.0, x + 6.0, cy + 3.0, 1.0, color);
    }

    pub(crate) fn switch_position(&mut self, action: &UiAction, on: bool) -> f32 {
        let key = switch_anim_key(action);
        let target = if on { 1.0 } else { 0.0 };
        let anim_gen = self.switch_anim_gen;
        let now = self.frame_time();
        let (ease, ms) = if matches!(action, UiAction::ToggleMemTarget(_)) {
            (motion::Ease::SWEEP, 220)
        } else {
            (motion::Ease::for_style(self.theme.style()), 160)
        };
        let duration = if self.motion_enabled {
            std::time::Duration::from_millis(ms)
        } else {
            std::time::Duration::ZERO
        };
        if let Some(entry) = self.switch_anims.get_mut(&key) {
            entry.tween.retarget(target, now, duration, ease);
            // A reappearing row has no visible predecessor. Never replay a
            // toggle that changed while its page (or scrolled row) was hidden.
            if !self.motion_enabled || anim_gen.wrapping_sub(entry.last_gen) > 1 {
                entry.tween.finish();
            }
            entry.last_gen = anim_gen;
            entry.pos = entry.tween.value(now);
            entry.pos
        } else {
            if self.switch_anims.len() >= 64
                && let Some((&evict_key, _)) =
                    self.switch_anims.iter().min_by_key(|(_, v)| v.last_gen)
            {
                self.switch_anims.remove(&evict_key);
            }
            self.switch_anims.insert(
                key,
                SwitchAnimState {
                    pos: target,
                    tween: motion::Tween::new(target, target, now, duration, ease),
                    last_gen: anim_gen,
                },
            );
            target
        }
    }

    pub(crate) fn draw_pill_switch(&mut self, sw_r: Rect, on: bool, action: UiAction) -> f32 {
        let pos = self.switch_position(&action, on);
        widgets::draw_pill_switch(
            &self.painter,
            &self.theme,
            &mut self.hit_regions,
            sw_r,
            pos,
            action,
        );
        pos
    }

    pub(crate) fn draw_mini_badge(&self, rect: Rect, text: &str) {
        widgets::draw_mini_badge(&self.painter, &self.theme, rect, text);
    }

    #[inline(never)]
    pub(crate) fn draw_outline_btn(
        &mut self,
        rect: Rect,
        label: &str,
        active: bool,
        danger: bool,
        action: UiAction,
    ) {
        self.draw_outline_btn_inner(
            rect,
            label,
            active,
            danger,
            action,
            !self.any_overlay_open(),
            1.0,
            FontStyle::Small,
        );
    }

    #[inline(never)]
    pub(crate) fn draw_outline_icon_btn(
        &mut self,
        rect: Rect,
        glyph: crate::painter::UiGlyph,
        label: &str,
        active: bool,
        danger: bool,
        action: UiAction,
    ) {
        let allow_hover = !self.any_overlay_open();
        widgets::draw_outline_btn(
            &self.painter,
            &self.theme,
            self.hover_pos,
            self.mouse_down,
            &mut self.hit_regions,
            rect,
            Some(glyph),
            label,
            active,
            danger,
            action,
            allow_hover,
            1.0,
            FontStyle::Small,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_outline_btn_inner(
        &mut self,
        rect: Rect,
        label: &str,
        active: bool,
        danger: bool,
        action: UiAction,
        allow_hover: bool,
        alpha: f32,
        font: FontStyle,
    ) {
        widgets::draw_outline_btn(
            &self.painter,
            &self.theme,
            self.hover_pos,
            self.mouse_down,
            &mut self.hit_regions,
            rect,
            None,
            label,
            active,
            danger,
            action,
            allow_hover,
            alpha,
            font,
        );
    }

    pub(crate) fn draw_primary_btn_inner(
        &mut self,
        rect: Rect,
        label: &str,
        action: UiAction,
        allow_hover: bool,
        alpha: f32,
    ) {
        widgets::draw_primary_btn(
            &self.painter,
            &self.theme,
            self.hover_pos,
            self.mouse_down,
            &mut self.hit_regions,
            rect,
            label,
            action,
            allow_hover,
            alpha,
        );
    }

    // One independent thumb per action family. Only controls painted on consecutive
    // frames animate; returning to a page starts at its actual selection.
    pub(crate) fn segment_position(
        &mut self,
        action: &UiAction,
        index: Option<usize>,
    ) -> Option<f32> {
        let s = self
            .segments
            .entry(std::mem::discriminant(action))
            .or_default();
        let continuous = self.switch_anim_gen.wrapping_sub(s.last_frame) <= 1;
        s.last_frame = self.switch_anim_gen;
        s.select(index, self.motion_enabled && continuous)
    }

    pub(crate) fn draw_paper_segments(
        &mut self,
        track: Rect,
        items: &[(&str, bool, UiAction)],
        allow_hover: bool,
    ) {
        let Some(first) = items.first() else {
            return;
        };
        let t = self.theme;
        let w = (track.w - 4.) / items.len() as f32;
        let rect = |i: f32| Rect::new(track.x + 2. + w * i, track.y + 2., w, track.h - 4.);
        let selected = items.iter().position(|item| item.1);
        self.painter.fill_rounded_rect(track, 8., &t.track);
        if let Some(pos) = self.segment_position(&first.2, selected) {
            let thumb = rect(pos);
            let fill = if t.mode == ThemeMode::Dark {
                fade_color(t.ink, 0.13)
            } else {
                t.surface
            };
            self.painter.draw_shadow_rounded_rect(thumb, 6., 0.45);
            self.painter.fill_rounded_rect(thumb, 6., &fill);
        }
        for (i, (name, on, action)) in items.iter().enumerate() {
            let r = rect(i as f32);
            let hover = allow_hover && r.contains(self.hover_pos.0, self.hover_pos.1);
            self.painter.draw_text(
                name,
                r,
                FontStyle::Small,
                TextAlign::Center,
                if *on || hover { &t.text_1 } else { &t.text_2 },
            );
            self.push_hit(r, action.clone());
            if self.permission_focus.as_ref() == Some(action) && !self.any_overlay_open() {
                self.painter.stroke_rounded_rect(r, 5.5, 2., &t.focus);
            }
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_segmented_two(
        &mut self,
        track_r: Rect,
        first_w: f32,
        first_label: &str,
        second_label: &str,
        first_active: bool,
        first_action: UiAction,
        second_action: UiAction,
    ) {
        let allow_hover = !self.any_overlay_open() && !self.col_menu_open;
        let anim_t = self
            .segment_position(&first_action, Some(usize::from(!first_active)))
            .unwrap_or_default();
        widgets::draw_segmented_two(
            &self.painter,
            &self.theme,
            self.hover_pos,
            allow_hover,
            &mut self.hit_regions,
            track_r,
            first_w,
            first_label,
            second_label,
            first_active,
            anim_t,
            first_action,
            second_action,
        );
    }

    #[inline(never)]
    pub(crate) fn push_hit(&mut self, rect: Rect, action: UiAction) {
        self.hit_regions.push(HitRegion { rect, action });
    }
}

mod ui_util;
pub use ui_util::extract_exe_from_cmd;
pub(crate) use ui_util::*;

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
