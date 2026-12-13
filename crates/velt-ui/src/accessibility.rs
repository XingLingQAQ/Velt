//! Read-only UI Automation fragment tree for the custom-drawn window.
//! COM objects only hold weak references to immutable, serializable snapshots.
//! Neither AppState, VeltUi, GDI nor a Direct2D object is accessed by callbacks.
#![allow(non_upper_case_globals)] // win32 constants are used as match arms
use super::{
    ActiveTab, AppState, ContextMenuState, DeleteConfirmTarget, FocusedInput, MENU_PAD, MENU_SEP_H,
    Rect, UiAction as A, VeltUi, overlay_navigation::Layer, tabs,
};
use std::sync::{Arc, RwLock, Weak};
use windows::Win32::{
    Foundation::{E_NOTIMPL, E_OUTOFMEMORY, HWND, LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    System::{
        Com::SAFEARRAY,
        Ole::{SafeArrayCreateVector, SafeArrayDestroy, SafeArrayPutElement},
        Variant::{VARIANT, VT_I4},
    },
    UI::{Accessibility::*, Input::KeyboardAndMouse::GetFocus, WindowsAndMessaging::GetClientRect},
};
use windows_core::{Error, HRESULT, IUnknown, Result, implement};

#[derive(Clone)]
struct Node {
    id: String,
    name: String,
    kind: UIA_CONTROLTYPE_ID,
    rect: UiaRect,
    value: Option<String>,
    selected: Option<bool>,
    checked: Option<bool>,
    expanded: Option<bool>,
    enabled: bool,
    focused: bool,
    keyboard_stop: bool,
}
impl Node {
    fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        kind: UIA_CONTROLTYPE_ID,
        rect: UiaRect,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind,
            rect,
            value: None,
            selected: None,
            checked: None,
            expanded: None,
            enabled: true,
            focused: false,
            keyboard_stop: true,
        }
    }
    fn focusable(&self) -> bool {
        self.enabled
            && self.keyboard_stop
            && !matches!(self.kind, UIA_TextControlTypeId | UIA_TitleBarControlTypeId)
    }
    fn property(&self, id: UIA_PROPERTY_ID, dialog: bool) -> VARIANT {
        match id {
            UIA_NamePropertyId => self.name.as_str().into(),
            UIA_AutomationIdPropertyId => self.id.as_str().into(),
            UIA_ControlTypePropertyId => self.kind.0.into(),
            UIA_IsKeyboardFocusablePropertyId => self.focusable().into(),
            UIA_HasKeyboardFocusPropertyId => self.focused.into(),
            UIA_IsEnabledPropertyId => self.enabled.into(),
            UIA_IsContentElementPropertyId | UIA_IsControlElementPropertyId => true.into(),
            UIA_IsOffscreenPropertyId => (self.rect.width <= 0. || self.rect.height <= 0.).into(),
            UIA_IsDialogPropertyId => dialog.into(),
            UIA_SelectionItemIsSelectedPropertyId => {
                self.selected.map(Into::into).unwrap_or_default()
            }
            UIA_ToggleToggleStatePropertyId => self
                .checked
                .map(|v| VARIANT::from(i32::from(v)))
                .unwrap_or_default(),
            UIA_ExpandCollapseExpandCollapseStatePropertyId => self
                .expanded
                .map(|v| VARIANT::from(i32::from(v)))
                .unwrap_or_default(),
            UIA_ValueValuePropertyId => self.value.as_deref().map(Into::into).unwrap_or_default(),
            UIA_ItemStatusPropertyId if self.checked.is_some() => if self.checked == Some(true) {
                velt_core::i18n::strings().ui_accessibility.state_checked
            } else {
                velt_core::i18n::strings().ui_accessibility.state_unchecked
            }
            .into(),
            UIA_ItemStatusPropertyId if self.selected == Some(true) => velt_core::i18n::strings()
                .ui_accessibility
                .state_selected
                .into(),
            UIA_ItemStatusPropertyId if self.expanded.is_some() => if self.expanded == Some(true) {
                velt_core::i18n::strings().ui_accessibility.state_expanded
            } else {
                velt_core::i18n::strings().ui_accessibility.state_collapsed
            }
            .into(),
            _ => VARIANT::default(),
        }
    }
}
struct Tree {
    root: Node,
    nodes: Vec<Node>,
    dialog: bool,
}
impl Tree {
    fn focus(&self) -> Option<&Node> {
        self.nodes
            .iter()
            .find(|n| n.focused)
            .or_else(|| self.root.focused.then_some(&self.root))
    }
    /// Restrict selection events to transitions of a still-present control.
    /// Merely paging sampled processes into view is not a user selection.
    fn new_selection<'a>(&'a self, previous: &Self) -> Option<&'a Node> {
        self.nodes.iter().find(|n| {
            n.selected == Some(true)
                && previous
                    .node(&n.id)
                    .is_some_and(|old| old.selected == Some(false))
        })
    }
    fn node(&self, id: &str) -> Option<&Node> {
        if id == "window" {
            Some(&self.root)
        } else {
            self.nodes.iter().find(|n| n.id == id)
        }
    }
}
pub(super) struct Feed {
    hwnd: isize,
    data: RwLock<Arc<Tree>>,
}
#[derive(Clone)]
struct Link {
    feed: Weak<Feed>,
    id: String,
}
fn gone() -> Error {
    Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))
}
impl Link {
    fn tree(&self) -> Result<Arc<Tree>> {
        let feed = self.feed.upgrade().ok_or_else(gone)?;
        let tree = feed.data.read().map_err(|_| gone())?.clone();
        if tree.node(&self.id).is_none() {
            return Err(gone());
        }
        Ok(tree)
    }
    fn root(&self) -> Root {
        Root(Self {
            feed: self.feed.clone(),
            id: "window".into(),
        })
    }
    fn child(&self, id: &str) -> Child {
        Child(Self {
            feed: self.feed.clone(),
            id: id.to_owned(),
        })
    }
    fn navigate(&self, d: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let tree = self.tree()?;
        let nodes = &tree.nodes;
        let target = if self.id == "window" {
            match d {
                NavigateDirection_FirstChild => nodes.first(),
                NavigateDirection_LastChild => nodes.last(),
                _ => None,
            }
        } else {
            let i = nodes
                .iter()
                .position(|n| n.id == self.id)
                .ok_or_else(gone)?;
            match d {
                NavigateDirection_Parent => return Ok(self.root().into()),
                NavigateDirection_NextSibling => nodes.get(i + 1),
                NavigateDirection_PreviousSibling => i.checked_sub(1).and_then(|j| nodes.get(j)),
                _ => None,
            }
        };
        // windows-rs encodes the successful null interface for an absent child
        // or unsupported pattern as Error::empty (S_OK with null out pointer).
        target
            .map(|n| self.child(&n.id).into())
            .ok_or_else(Error::empty)
    }
    fn runtime_id(&self) -> Result<*mut SAFEARRAY> {
        self.tree()?;
        if self.id == "window" {
            return Ok(std::ptr::null_mut());
        }
        // HWND prefix is supplied by UIA. No vector offset or sampling
        // counter participates, so resorting cannot retarget another process.
        let hash = self.id.bytes().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
        });
        let ids = [UiaAppendRuntimeId as i32, hash as i32, (hash >> 32) as i32];
        // SAFETY: vector elements are VT_I4; transfer ownership to UIA on
        // success only. No Rust-owned component is referenced by the array.
        unsafe {
            let out = SafeArrayCreateVector(VT_I4, 0, ids.len() as u32);
            if out.is_null() {
                return Err(Error::from_hresult(E_OUTOFMEMORY));
            }
            for (i, x) in ids.iter().enumerate() {
                if let Err(err) =
                    SafeArrayPutElement(out, &(i as i32), std::ptr::from_ref(x).cast())
                {
                    let _ = SafeArrayDestroy(out);
                    return Err(err);
                }
            }
            Ok(out)
        }
    }
}
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot
)]
struct Root(Link);
#[implement(IRawElementProviderSimple, IRawElementProviderFragment)]
struct Child(Link);
macro_rules! provider {
    ($t:ty) => {
        impl IRawElementProviderSimple_Impl for $t {
            fn ProviderOptions(&self) -> Result<ProviderOptions> {
                Ok(ProviderOptions_ServerSideProvider)
            }
            fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
                Err(Error::empty())
            }
            fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
                let tree = self.0.tree()?;
                Ok(tree
                    .node(&self.0.id)
                    .ok_or_else(gone)?
                    .property(id, self.0.id == "window" && tree.dialog))
            }
            fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
                if self.0.id != "window" {
                    return Err(Error::empty());
                }
                let feed = self.0.feed.upgrade().ok_or_else(gone)?;
                // SAFETY: hwnd belongs to the controller that owns this feed.
                unsafe { UiaHostProviderFromHwnd(HWND(feed.hwnd as _)) }
            }
        }
        impl IRawElementProviderFragment_Impl for $t {
            fn Navigate(&self, d: NavigateDirection) -> Result<IRawElementProviderFragment> {
                self.0.navigate(d)
            }
            fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
                self.0.runtime_id()
            }
            fn BoundingRectangle(&self) -> Result<UiaRect> {
                Ok(self.0.tree()?.node(&self.0.id).ok_or_else(gone)?.rect)
            }
            fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
                Ok(std::ptr::null_mut())
            }
            fn SetFocus(&self) -> Result<()> {
                Err(Error::from_hresult(E_NOTIMPL))
            }
            fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
                self.0.tree()?;
                Ok(self.0.root().into())
            }
        }
    };
}
provider!(Root_Impl);
provider!(Child_Impl);
impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let tree = self.0.tree()?;
        let hit =
            |r: UiaRect| x >= r.left && x < r.left + r.width && y >= r.top && y < r.top + r.height;
        if !hit(tree.root.rect) {
            return Err(Error::empty());
        }
        if let Some(n) = tree.nodes.iter().rev().find(|n| hit(n.rect)) {
            return Ok(self.0.child(&n.id).into());
        }
        Ok(self.0.root().into())
    }
    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let tree = self.0.tree()?;
        let n = tree.focus().ok_or_else(Error::empty)?;
        if n.id == "window" {
            Ok(self.0.root().into())
        } else {
            Ok(self.0.child(&n.id).into())
        }
    }
}

struct Layout {
    origin: POINT,
    w: f32,
    h: f32,
    sx: f32,
    sy: f32,
}
impl Layout {
    fn rect(&self, r: Rect) -> UiaRect {
        let x = r.x.clamp(0., self.w);
        let y = r.y.clamp(0., self.h);
        UiaRect {
            left: f64::from(self.origin.x) + f64::from(x * self.sx),
            top: f64::from(self.origin.y) + f64::from(y * self.sy),
            width: f64::from(((r.x + r.w).clamp(x, self.w) - x) * self.sx),
            height: f64::from(((r.y + r.h).clamp(y, self.h) - y) * self.sy),
        }
    }
}

impl VeltUi {
    /// Expose only controls with a current hit region. These entries are for
    /// inspection, not command dispatch: no provider can synthesize a click.
    fn panel_control(&self, state: &AppState, action: &A, rect: UiaRect) -> Option<Node> {
        use super::{HistoryMetric, HunterMode, PerfMetric, ProcessFilter, ViewMode};
        let tab = |id: String, name: &str, selected: bool| {
            let mut n = Node::new(id, name, UIA_TabItemControlTypeId, rect);
            n.selected = Some(selected);
            n
        };
        let toggle = |id: &str, name: &str, checked: bool| {
            let mut n = Node::new(id, name, UIA_CheckBoxControlTypeId, rect);
            n.checked = Some(checked);
            n
        };
        let button = |id: &str, name: &str| Node::new(id, name, UIA_ButtonControlTypeId, rect);
        let mut n = match *action {
            A::SetMode(mode) => tab(
                format!("mode.{mode:?}"),
                if mode == ViewMode::Normal {
                    velt_core::i18n::strings().ui_accessibility.mode_simple
                } else {
                    velt_core::i18n::strings().ui_accessibility.mode_pro
                },
                mode == state.mode,
            ),
            A::SetFilter(f) => tab(
                format!("filter.{f:?}"),
                match f {
                    ProcessFilter::All => velt_core::i18n::strings().ui_processes.filter_all,
                    ProcessFilter::App => velt_core::i18n::strings().ui_processes.filter_app,
                    ProcessFilter::Background => velt_core::i18n::strings().ui_processes.filter_bg,
                    ProcessFilter::System => velt_core::i18n::strings().ui_processes.filter_system,
                    ProcessFilter::HighUsage => velt_core::i18n::strings().ui_processes.filter_high,
                },
                f == state.filter,
            ),
            A::TogglePause => toggle(
                "sampling.pause",
                velt_core::i18n::strings().ui_accessibility.toggle_pause,
                state.paused,
            ),
            A::ToggleLeakFilter => toggle(
                "filter.anomalies",
                velt_core::i18n::strings().ui_accessibility.toggle_anomalies,
                state.leak_filter_only,
            ),
            A::ToggleTreeView => toggle(
                "process.tree",
                velt_core::i18n::strings().ui_accessibility.toggle_tree,
                state.tree_view,
            ),
            A::ToggleCategory(c) => {
                let mut n = Node::new(
                    format!("category.{}", c.index()),
                    c.label(),
                    UIA_GroupControlTypeId,
                    rect,
                );
                n.expanded = Some(!state.collapsed_categories[c.index()]);
                n
            }
            A::EndSelected => {
                let mut n = button(
                    "process.end",
                    velt_core::i18n::strings().ui_hunter.btn_end_task,
                );
                n.enabled = state.selected_process.is_some();
                n
            }
            A::SelectMetric(metric) => tab(
                format!("metric.{metric:?}"),
                match metric {
                    PerfMetric::Cpu => "CPU",
                    PerfMetric::Memory => velt_core::i18n::strings().ui_performance.nav_memory,
                    PerfMetric::Gpu => "GPU",
                    PerfMetric::Npu => "NPU",
                    PerfMetric::Network => velt_core::i18n::strings().ui_performance.nav_network,
                    PerfMetric::Disk => velt_core::i18n::strings().ui_performance.nav_disk,
                    PerfMetric::History => velt_core::i18n::strings().ui_performance.nav_history,
                },
                self.active_metric == metric,
            ),
            A::SetHistoryMetric(metric) => tab(
                format!("history.{metric:?}"),
                match metric {
                    HistoryMetric::Cpu => velt_core::i18n::strings().ui_accessibility.hist_cpu,
                    HistoryMetric::Memory => velt_core::i18n::strings().ui_accessibility.hist_mem,
                    HistoryMetric::Disk => velt_core::i18n::strings().ui_accessibility.hist_disk,
                    HistoryMetric::Network => velt_core::i18n::strings().ui_accessibility.hist_net,
                },
                self.history_metric == metric,
            ),
            A::SetHistoryWindow7d(week) => tab(
                format!("history.week.{week}"),
                if week {
                    velt_core::i18n::strings().ui_accessibility.hist_7d
                } else {
                    velt_core::i18n::strings().ui_accessibility.hist_24h
                },
                self.history_window_7d == week,
            ),
            A::SetHunterMode(mode) => tab(
                format!("hunter.{mode:?}"),
                if mode == HunterMode::File {
                    velt_core::i18n::strings().ui_hunter.mode_file
                } else {
                    velt_core::i18n::strings()
                        .ui_accessibility
                        .hunter_port_query
                },
                self.hunter_mode == mode,
            ),
            A::RunHunterFileCheck => button(
                "hunter.file.check",
                velt_core::i18n::strings()
                    .ui_accessibility
                    .hunter_file_check,
            ),
            A::RunHunterPortQuery => button(
                "hunter.port.check",
                velt_core::i18n::strings()
                    .ui_accessibility
                    .hunter_port_query,
            ),
            A::JumpSettingsSection(index) => tab(
                format!("settings.section.{index}"),
                tabs::settings::settings_categories().get(index).copied()?,
                index == self.settings_category,
            ),
            A::ToggleFloatingPill => toggle(
                "settings.pill",
                velt_core::i18n::strings().ui_accessibility.settings_pill,
                self.floating_pill_enabled,
            ),
            A::ToggleTaskbarDisplay => toggle(
                "settings.taskbar",
                velt_core::i18n::strings().ui_accessibility.settings_taskbar,
                self.taskbar_display_enabled,
            ),
            A::ToggleFullscreenThrottleSampling => toggle(
                "settings.throttle",
                velt_core::i18n::strings()
                    .ui_accessibility
                    .settings_fs_throttle,
                self.fullscreen_throttle_sampling,
            ),
            A::ToggleFullscreenSilenceAlerts => toggle(
                "settings.silence",
                velt_core::i18n::strings()
                    .ui_accessibility
                    .settings_fs_silence,
                self.fullscreen_silence_alerts,
            ),
            A::RetrySettingsSave => button(
                "settings.retry",
                velt_core::i18n::strings()
                    .ui_accessibility
                    .settings_retry_save,
            ),
            A::ClearSettingsSearch => button(
                "settings.clear",
                velt_core::i18n::strings()
                    .ui_accessibility
                    .settings_clear_search,
            ),
            A::ClearSearch => button(
                "search.clear",
                velt_core::i18n::strings().ui_accessibility.search_clear,
            ),
            A::CheckForUpdates => button(
                "settings.update",
                velt_core::i18n::strings()
                    .ui_accessibility
                    .settings_check_update,
            ),
            A::OpenRunModal => button("task.open", velt_core::i18n::strings().ui_modals.run_title),
            _ => return None,
        };
        n.keyboard_stop = false;
        Some(n)
    }

    fn accessible_tree(&self, state: &AppState, layout: Layout, foreground: bool) -> Tree {
        let layer = self.extra_layer();
        let popup = self.close_modal_open
            || self.overlay.details.is_some()
            || self.context_menu.open
            || self.palette_open
            || self.delete_confirm.is_some()
            || layer.is_some();
        let view = layout.rect(Rect::new(0., 0., layout.w, layout.h));
        let i18n = velt_core::i18n::strings();
        let a11y = &i18n.ui_accessibility;
        let ms = &i18n.ui_modals;
        let title = if self.close_modal_open {
            ms.close_title.to_owned()
        } else if self.overlay.details.is_some() {
            ms.recent_msg_title.into()
        } else if self.context_menu.open {
            format!("{}{}", a11y.ctx_menu_prefix, self.context_menu.title)
        } else if self.palette_open {
            a11y.palette_name.into()
        } else if let Some(layer) = layer {
            match layer {
                Layer::Onboarding => i18n.onboarding.dialog_name.into(),
                Layer::Restart => a11y.restart_confirm_name.into(),
                Layer::Run => ms.run_title.into(),
                Layer::Wait => format!(
                    "{}{}",
                    a11y.wait_chain_prefix,
                    self.wait_chain_modal
                        .as_ref()
                        .map_or("", |w| w.summary.as_str())
                ),
                Layer::Picker => a11y.col_picker_name.into(),
                Layer::Columns => a11y.col_menu_name.into(),
                Layer::Update => a11y.update_name.into(),
            }
        } else if let Some(c) = &self.delete_confirm {
            match c {
                DeleteConfirmTarget::Process(p) => format!(
                    "{}{} {}，PID {}{}{}",
                    a11y.confirm_end_prefix,
                    if p.tree {
                        a11y.confirm_end_tree
                    } else {
                        a11y.confirm_end_proc
                    },
                    p.name,
                    p.root.0,
                    a11y.confirm_end_involves,
                    p.members.len()
                ),
                DeleteConfirmTarget::Logoff { session } => {
                    format!(
                        "{}{}{}",
                        a11y.confirm_logoff_prefix, session.username, a11y.confirm_logoff_suffix
                    )
                }
                DeleteConfirmTarget::Service { name } => {
                    format!(
                        "{}{name}{}",
                        a11y.confirm_del_svc_prefix, a11y.confirm_del_svc_suffix
                    )
                }
                DeleteConfirmTarget::Startup { name, .. } => {
                    format!("{}{name}", a11y.confirm_del_startup_prefix)
                }
            }
        } else {
            format!("Velt · {}", self.active_tab.title())
        };
        let mut root = Node::new("window", title, UIA_WindowControlTypeId, view);
        let mut nodes = Vec::with_capacity(24);
        let mut add = |id: &str,
                       name: &str,
                       role: UIA_CONTROLTYPE_ID,
                       rect: Rect,
                       focus: bool,
                       checked: Option<bool>,
                       value: Option<&str>| {
            let mut n = Node::new(id, name, role, layout.rect(rect));
            n.focused = focus && foreground;
            n.checked = checked;
            n.value = value.map(str::to_owned);
            nodes.push(n);
        };
        let hit = |act: &A| {
            self.hit_regions
                .iter()
                .rev()
                .find(|h| h.action == *act && (h.rect.w < self.width || h.rect.h < self.height))
                .map(|h| h.rect)
        };
        if self.close_modal_open {
            for (i, (a, name)) in [
                (A::CloseModalCancel, ms.btn_cancel),
                (A::CloseModalToggleRemember, a11y.close_remember),
                (A::CloseModalMinimizeToTray, ms.close_minimize_tray),
                (A::CloseModalExit, a11y.close_exit),
            ]
            .iter()
            .enumerate()
            {
                if let Some(rect) = hit(a) {
                    let chk = i == 1;
                    add(
                        &format!("close.{i}"),
                        name,
                        if chk {
                            UIA_CheckBoxControlTypeId
                        } else {
                            UIA_ButtonControlTypeId
                        },
                        rect,
                        self.overlay.close.unwrap_or(0) == i,
                        chk.then_some(self.close_modal_remember),
                        None,
                    );
                }
            }
        } else if let Some(layer) = layer {
            for i in 0..self.stop_count(layer) {
                let act = self.stop_action(layer, i);
                let rect = if layer == Layer::Update && i == 1 {
                    self.hit_regions
                        .iter()
                        .skip_while(|h| h.action != A::DismissUpdatePopup)
                        .find(|h| h.action == A::OpenReleasePage)
                        .map(|h| h.rect)
                } else {
                    hit(&act)
                };
                let Some(rect) = rect else { continue };
                let mut check = None;
                let name = match act {
                    A::CloseWaitChainModal => a11y.close_wait_chain,
                    A::FocusRunInput => a11y.run_input_name,
                    A::ToggleRunAsAdmin => {
                        check = Some(self.run_as_admin);
                        ms.run_as_admin
                    }
                    A::CloseRunModal | A::CancelRestartExplorer => ms.btn_cancel,
                    A::SubmitRunModal => ms.btn_ok,
                    A::ConfirmRestartExplorer => ms.restart_explorer_confirm,
                    A::CloseColPicker => ms.btn_done,
                    A::ResetProcCols => ms.btn_reset_default,
                    A::OpenRunModal => ms.run_title,
                    A::RequestRestartExplorer => i18n.ui_processes.menu_restart_explorer,
                    A::ExportCsv(_) => i18n.ui_processes.menu_export_csv,
                    A::ToggleTreeView => {
                        check = Some(state.tree_view);
                        i18n.ui_processes.menu_tree_view
                    }
                    A::ToggleLeakFilter => {
                        check = Some(self.proc_leak_filter);
                        i18n.ui_processes.menu_only_anomalies
                    }
                    A::ToggleProcCol(c) => {
                        let (name, on) = [
                            (i18n.ui_processes.col_status, self.show_col_status),
                            ("GPU %", self.show_col_gpu),
                            (i18n.ui_processes.menu_col_disk, self.show_col_disk),
                            (i18n.ui_processes.menu_col_net, self.show_col_net),
                            (i18n.ui_processes.menu_col_threads, self.show_col_threads),
                        ][c];
                        check = Some(on);
                        name
                    }
                    A::ToggleExtraProcCol(bit) => {
                        check = Some(self.proc_extra_cols & bit != 0);
                        tabs::processes::EXTRA_PROC_COLS
                            .iter()
                            .find(|x| x.bit == bit)
                            .map_or(a11y.extra_col_fallback, |x| x.label())
                    }
                    A::SkipUpdateVersion => i18n.ui_nav.update_btn_skip,
                    A::DismissUpdatePopup => a11y.dismiss_update,
                    A::InstallUpdate => i18n.ui_nav.update_btn_update_now,
                    A::OpenReleasePage if i == 1 => i18n.ui_nav.update_btn_changelog,
                    A::OpenReleasePage => i18n.ui_nav.update_btn_release_page,
                    A::SetLanguage(lang) => {
                        check = Some(self.language == lang);
                        if lang == velt_core::i18n::Language::Auto {
                            i18n.ui_settings.lang_follow_system
                        } else {
                            lang.resolve().meta().native_name
                        }
                    }
                    A::SetThemeFollowSystem => {
                        check = Some(self.theme_follow_system);
                        i18n.onboarding.theme_system
                    }
                    A::SetThemeDark(dark) => {
                        check = Some(
                            !self.theme_follow_system
                                && (self.theme.mode == crate::ThemeMode::Dark) == dark,
                        );
                        if dark {
                            i18n.onboarding.theme_dark
                        } else {
                            i18n.onboarding.theme_light
                        }
                    }
                    A::SetDefaultRunAsAdmin(admin) => {
                        check = Some(self.default_run_as_admin == admin);
                        if admin {
                            i18n.ui_settings.perm_admin
                        } else {
                            i18n.ui_settings.perm_standard
                        }
                    }
                    A::SetAutostartStrategy(strat) => {
                        let cur =
                            if matches!(self.elevated_autostart, crate::AutostartState::Enabled) {
                                2u8
                            } else if matches!(
                                self.launch_at_startup,
                                crate::AutostartState::Enabled
                            ) {
                                1u8
                            } else {
                                0u8
                            };
                        check = Some(cur == strat);
                        match strat {
                            1 => i18n.ui_settings.autostart_standard,
                            2 => i18n.ui_settings.autostart_admin,
                            _ => i18n.ui_settings.autostart_off,
                        }
                    }
                    A::ToggleIfeo => {
                        check = Some(self.ifeo_enabled);
                        i18n.onboarding.row_ifeo_title
                    }
                    A::ToggleFloatingPill => {
                        check = Some(self.floating_pill_enabled);
                        i18n.onboarding.row_floating_pill_title
                    }
                    A::ToggleTaskbarDisplay => {
                        check = Some(self.taskbar_display_enabled);
                        i18n.onboarding.row_taskbar_capsule_title
                    }
                    A::SetSampleInterval(ms) => {
                        check = Some(match ms {
                            500 => self.sample_interval_ms <= 500,
                            2000 => self.sample_interval_ms >= 2000,
                            _ => self.sample_interval_ms > 500 && self.sample_interval_ms < 2000,
                        });
                        match ms {
                            500 => i18n.ui_settings.interval_05s,
                            2000 => i18n.ui_settings.interval_20s,
                            _ => i18n.ui_settings.interval_10s,
                        }
                    }
                    A::SkipOnboarding => i18n.onboarding.btn_skip,
                    A::OnboardingPrevStep => i18n.onboarding.btn_back,
                    A::OnboardingNextStep => i18n.onboarding.btn_next,
                    A::CompleteOnboarding => i18n.onboarding.btn_get_started,
                    _ => continue,
                };
                let kind = if act == A::FocusRunInput {
                    UIA_EditControlTypeId
                } else if check.is_some() {
                    UIA_CheckBoxControlTypeId
                } else {
                    UIA_ButtonControlTypeId
                };
                let is_focused = self.focused_stop(layer) == i
                    && !(layer == Layer::Onboarding && !self.overlay.onboarding_focus_visible);
                // A command line may contain a token. Do not export it.
                add(
                    &format!("layer.{layer:?}.{i}"),
                    name,
                    kind,
                    rect,
                    is_focused,
                    check,
                    None,
                );
            }
        } else if let Some(msg) = self.visible_message() {
            add(
                "message",
                a11y.msg_content,
                UIA_TextControlTypeId,
                Rect::default(),
                false,
                None,
                Some(msg),
            );
            if let Some(rect) = hit(&A::ToggleMessageDetails) {
                add(
                    "message.close",
                    ms.btn_close,
                    UIA_ButtonControlTypeId,
                    rect,
                    true,
                    None,
                    None,
                );
            }
        } else if self.context_menu.open {
            let m = &self.context_menu;
            let alpha = self.menu_progress.clamp(0., 1.);
            let (main, mut y, _) = m.compute_main_rect(self.width, self.height, alpha);
            let mut visit = |items: &[super::ContextMenuItem],
                             r: Rect,
                             mut top: f32,
                             sub: bool,
                             focus: Option<usize>| {
                for (i, item) in items.iter().enumerate() {
                    if item.separator_before {
                        top += MENU_SEP_H;
                    }
                    let h = ContextMenuState::item_height(item);
                    let begin = top.max(r.y + MENU_PAD);
                    let end = (top + h).min(r.y + r.h - MENU_PAD);
                    top += h;
                    if end <= begin {
                        continue;
                    }
                    let rect = layout.rect(Rect::new(r.x + 5., begin, r.w - 10., end - begin));
                    let mut n = Node::new(
                        format!("menu.{sub}.{i}"),
                        item.label,
                        if item.is_header {
                            UIA_TextControlTypeId
                        } else {
                            UIA_MenuItemControlTypeId
                        },
                        rect,
                    );
                    n.enabled = item.enabled && !item.is_header;
                    n.focused = foreground && n.enabled && focus == Some(i);
                    if !item.submenu.is_empty() {
                        n.expanded = Some(m.active_submenu == Some(i));
                    }
                    nodes.push(n);
                }
            };
            y -= self.context_menu_scroll;
            visit(
                &m.items,
                main,
                y,
                false,
                self.overlay.menu.filter(|_| self.overlay.submenu.is_none()),
            );
            if let (Some(i), Some(r)) = (m.active_submenu, m.submenu_rect)
                && let Some(parent) = m.items.get(i)
            {
                visit(
                    &parent.submenu,
                    r,
                    r.y + MENU_PAD - m.submenu_scroll_y,
                    true,
                    self.overlay.submenu,
                );
            }
        } else if self.palette_open {
            if let Some(pair) = self
                .hit_regions
                .windows(2)
                .rev()
                .find(|h| h[0].action == A::ClosePalette && h[1].action == A::None)
            {
                let r = pair[1].rect;
                add(
                    "palette.input",
                    a11y.palette_input,
                    UIA_EditControlTypeId,
                    Rect::new(r.x + 14., r.y + 14., r.w - 28., 36.),
                    true,
                    None,
                    None,
                );
            }
            let list = self.palette_suggestions(state);
            for (i, (label, _, _)) in list.iter().enumerate() {
                if let Some(r) = hit(&A::ExecutePaletteIdx(i)) {
                    let mut n = Node::new(
                        format!("suggest.{i}"),
                        label,
                        UIA_ListItemControlTypeId,
                        layout.rect(r),
                    );
                    n.selected = Some(i == self.palette_selected);
                    nodes.push(n);
                }
            }
        } else if self.delete_confirm.is_some() {
            if let Some(r) = hit(&A::CancelDeleteConfirm) {
                add(
                    "confirm.cancel",
                    ms.btn_cancel,
                    UIA_ButtonControlTypeId,
                    r,
                    self.overlay.confirm != Some(1),
                    None,
                    None,
                );
            }
            if let Some(a) = &self.overlay.confirm_action
                && super::confirmation_matches(self.delete_confirm.as_ref(), a)
                && let Some(r) = hit(a)
            {
                let label = match a {
                    A::ConfirmEndProcess(_) => ms.end_proc_confirm,
                    A::ConfirmLogoffSession(_) => ms.logoff_confirm,
                    _ => ms.delete_confirm,
                };
                add(
                    "confirm.accept",
                    label,
                    UIA_ButtonControlTypeId,
                    r,
                    self.overlay.confirm == Some(1),
                    None,
                    None,
                );
            }
        } else {
            add(
                "title",
                "Velt",
                UIA_TitleBarControlTypeId,
                Rect::new(0., 0., self.width, 36.),
                false,
                None,
                None,
            );
            for (a, id, label) in [
                (A::WinMinimize, "minimize", a11y.win_minimize),
                (
                    A::WinMaximize,
                    "maximize",
                    if self.is_maximized {
                        a11y.win_restore
                    } else {
                        a11y.win_maximize
                    },
                ),
                (A::WinClose, "close", ms.btn_close),
                (A::ToggleAlwaysOnTop, "pin", a11y.win_pin),
                (A::OpenPalette, "palette", a11y.palette_name),
                (A::ToggleColMenu, "columns", a11y.col_options),
            ] {
                if let Some(r) = hit(&a) {
                    add(
                        id,
                        label,
                        UIA_ButtonControlTypeId,
                        r,
                        false,
                        (a == A::ToggleAlwaysOnTop).then_some(self.always_on_top),
                        None,
                    );
                }
            }
            for (a, id, label, input, value) in [
                (
                    A::FocusSearch,
                    "search",
                    a11y.input_search_proc,
                    FocusedInput::Search,
                    state.search_query.as_str(),
                ),
                (
                    A::FocusSettingsSearch,
                    "settings.search",
                    a11y.input_search_settings,
                    FocusedInput::SettingsSearch,
                    self.settings_search.as_str(),
                ),
                (
                    A::FocusCustomAccentInput,
                    "settings.accent",
                    a11y.input_custom_accent,
                    FocusedInput::CustomAccent,
                    self.custom_accent_input.as_str(),
                ),
                (
                    A::FocusRuleInput,
                    "settings.rule",
                    a11y.input_rule_proc,
                    FocusedInput::RuleInput,
                    self.rule_input.as_str(),
                ),
                (
                    A::FocusRuleMemory,
                    "settings.rule.memory",
                    a11y.input_mem_threshold,
                    FocusedInput::RuleMemory,
                    self.rule_memory_input.as_str(),
                ),
                if self.hunter_mode == super::HunterMode::Port {
                    (
                        A::FocusHunterInput,
                        "hunter.port",
                        a11y.hunter_port_query,
                        FocusedInput::HunterPort,
                        self.hunter_port_input.as_str(),
                    )
                } else {
                    (
                        A::FocusHunterInput,
                        "hunter.file",
                        a11y.hunter_file_check,
                        FocusedInput::HunterFile,
                        self.hunter_file_input.as_str(),
                    )
                },
            ] {
                if let Some(r) = hit(&a) {
                    add(
                        id,
                        label,
                        UIA_EditControlTypeId,
                        r,
                        self.focused_input == input,
                        None,
                        Some(value),
                    );
                }
            }
            if let Some(status) = self.permission_status_rect {
                add(
                    "settings.permission.status",
                    if self.is_elevated {
                        a11y.perm_admin
                    } else {
                        a11y.perm_standard
                    },
                    UIA_TextControlTypeId,
                    status,
                    false,
                    None,
                    None,
                );
            }
            if !self.is_elevated
                && let Some(r) = hit(&A::RequestElevation)
            {
                add(
                    "settings.permission.restart",
                    tabs::settings::elevate_label(),
                    UIA_ButtonControlTypeId,
                    r,
                    self.permission_focus == Some(A::RequestElevation),
                    None,
                    None,
                );
            }
            for (admin, id, label) in [
                (
                    false,
                    "settings.permission.default.user",
                    a11y.default_perm_standard,
                ),
                (
                    true,
                    "settings.permission.default.admin",
                    a11y.default_perm_admin,
                ),
            ] {
                let action = A::SetDefaultRunAsAdmin(admin);
                if let Some(r) = hit(&action) {
                    let mut item =
                        Node::new(id, label, UIA_RadioButtonControlTypeId, layout.rect(r));
                    item.selected = Some(self.default_run_as_admin == admin);
                    item.focused = foreground && self.permission_focus.as_ref() == Some(&action);
                    if self.default_permission_pending {
                        item.name.push_str(a11y.unsaved_suffix);
                    }
                    nodes.push(item);
                }
            }
            let mut visible = self.cached_proc_items.iter();
            for h in &self.hit_regions {
                match h.action {
                    A::SelectTab(tab) => {
                        let mut n = Node::new(
                            format!("tab.{tab:?}"),
                            tab.title(),
                            UIA_TabItemControlTypeId,
                            layout.rect(h.rect),
                        );
                        n.selected = Some(tab == self.active_tab);
                        nodes.push(n);
                    }
                    A::SelectProcess(pid, created) if self.active_tab == ActiveTab::Processes => {
                        let id = (pid, created);
                        let Some(item) =
                            visible.find(|item| item.focus_key(state.mode) == Some(id))
                        else {
                            continue;
                        };
                        let mut n = Node::new(
                            format!("process.{pid}.{created}"),
                            format!("{}，PID {pid}", item.row.name),
                            UIA_ListItemControlTypeId,
                            layout.rect(h.rect),
                        );
                        n.selected = Some(state.selected_process == Some(id));
                        n.focused = foreground
                            && n.selected == Some(true)
                            && self.focused_input == FocusedInput::None;
                        if item.has_children {
                            n.expanded = Some(item.is_expanded);
                        }
                        nodes.push(n);
                    }
                    // A group summary and its chevron share one action. Retain
                    // one node, distinct from the selectable representative row.
                    A::ToggleExpandPid(pid)
                        if self.active_tab == ActiveTab::Processes
                            && state.mode == super::ViewMode::Normal
                            && h.rect.w > 24.0 =>
                    {
                        if let Some(item) = visible.clone().find(|item| {
                            item.row.pid == pid
                                && item.has_children
                                && item.is_expanded
                                && item.category_header.is_none()
                        }) {
                            let mut n = Node::new(
                                format!("group.{pid}.{}", item.row.create_time),
                                format!(
                                    "{}{}{}{}",
                                    item.row.name,
                                    a11y.group_procs_mid,
                                    item.row.child_count,
                                    a11y.group_procs_suffix
                                ),
                                UIA_GroupControlTypeId,
                                layout.rect(h.rect),
                            );
                            n.expanded = Some(true);
                            n.keyboard_stop = false;
                            nodes.push(n);
                        }
                    }
                    A::ToggleExpandUserGroup(session_id, ref group_key)
                        if self.active_tab == ActiveTab::Users =>
                    {
                        if let Some(super::UserFlatEntry::ProcessGroup {
                            name,
                            count,
                            expanded,
                            ..
                        }) = self.users_flat_rows.iter().find(|entry| {
                            matches!(
                                entry,
                                super::UserFlatEntry::ProcessGroup {
                                    session_id: sid,
                                    group_key: key,
                                    ..
                                } if *sid == session_id && key == group_key
                            )
                        }) {
                            let mut n = Node::new(
                                format!("user.group.{session_id}.{group_key}"),
                                format!(
                                    "{name}{}{count}{}",
                                    a11y.group_procs_mid, a11y.group_procs_suffix
                                ),
                                UIA_GroupControlTypeId,
                                layout.rect(h.rect),
                            );
                            n.expanded = Some(*expanded);
                            n.keyboard_stop = false;
                            nodes.push(n);
                        }
                    }
                    _ => {
                        if let Some(n) = self.panel_control(state, &h.action, layout.rect(h.rect))
                            && !nodes.iter().any(|existing| existing.id == n.id)
                        {
                            nodes.push(n);
                        }
                    }
                }
            }
        }
        root.focused = foreground && !nodes.iter().any(|n| n.focused);
        Tree {
            root,
            nodes,
            dialog: popup,
        }
    }

    pub(super) fn publish_accessibility(&mut self, hwnd: HWND, state: &AppState) {
        let Some(feed) = self.ax_feed.as_ref() else {
            return;
        };
        if feed.hwnd != hwnd.0 as isize {
            self.ax_feed = None;
            return;
        }
        let (mut origin, mut client) = (POINT::default(), Default::default());
        // SAFETY: on the GUI thread, with the same paint HWND, no external windows.
        let focused = unsafe {
            if !ClientToScreen(hwnd, &mut origin).as_bool()
                || GetClientRect(hwnd, &mut client).is_err()
            {
                return;
            }
            GetFocus() == hwnd
        };
        let (w, h) = (self.width.max(1.), self.height.max(1.));
        let layout = Layout {
            origin,
            w,
            h,
            sx: client.right as f32 / w,
            sy: client.bottom as f32 / h,
        };
        let next = Arc::new(self.accessible_tree(state, layout, focused));
        let Ok(mut tree) = feed.data.write() else {
            return;
        };
        let changed = tree.focus().map(|n| &n.id) != next.focus().map(|n| &n.id);
        let structure = tree.dialog != next.dialog || tree.root.name != next.root.name;
        let selected = if focused && !changed {
            next.new_selection(&tree)
        } else {
            None
        };
        *tree = next.clone();
        drop(tree);
        // Do not call UIA while the lock is held. Announce only real changes,
        // never a changing CPU sample, hover tick or caret animation.
        // SAFETY: UiaClientsAreListening is a stateless Win32 query safe to call on the UI thread.
        let clients_listening = unsafe { UiaClientsAreListening().as_bool() };
        if (changed || structure || selected.is_some()) && clients_listening {
            let link = Link {
                feed: Arc::downgrade(feed),
                id: "window".into(),
            };
            if structure {
                let root: IRawElementProviderSimple = link.root().into();
                // SAFETY: root is a valid COM provider backed by feed and no lock is held.
                let _ = unsafe {
                    UiaRaiseStructureChangedEvent(
                        &root,
                        StructureChangeType_ChildrenInvalidated,
                        std::ptr::null_mut(),
                        0,
                    )
                };
            }
            if let Some(n) = selected {
                let p: IRawElementProviderSimple = link.child(&n.id).into();
                // SAFETY: selected belongs to the newly published tree and no lock is held.
                let _ = unsafe {
                    UiaRaiseAutomationEvent(&p, UIA_SelectionItem_ElementSelectedEventId)
                };
            }
            if changed && let Some(n) = next.focus() {
                let p: IRawElementProviderSimple = if n.id == "window" {
                    link.root().into()
                } else {
                    link.child(&n.id).into()
                };
                // SAFETY: p is a valid COM provider in the published tree and no lock is held.
                let _ = unsafe { UiaRaiseAutomationEvent(&p, UIA_AutomationFocusChangedEventId) };
            }
        }
    }
    pub fn uia_object(
        &mut self,
        hwnd: HWND,
        wp: WPARAM,
        lp: LPARAM,
        state: &AppState,
    ) -> Option<LRESULT> {
        if lp.0 as i32 != UiaRootObjectId || hwnd.0.is_null() {
            return None;
        }
        if self
            .ax_feed
            .as_ref()
            .is_none_or(|f| f.hwnd != hwnd.0 as isize)
        {
            let root = Node::new(
                "window",
                "Velt",
                UIA_WindowControlTypeId,
                UiaRect::default(),
            );
            self.ax_feed = Some(Arc::new(Feed {
                hwnd: hwnd.0 as isize,
                data: RwLock::new(Arc::new(Tree {
                    root,
                    nodes: Vec::new(),
                    dialog: false,
                })),
            }));
        }
        self.publish_accessibility(hwnd, state);
        let feed = self.ax_feed.as_ref()?;
        let p: IRawElementProviderSimple = Root(Link {
            feed: Arc::downgrade(feed),
            id: "window".into(),
        })
        .into();
        // SAFETY: validated object id and the original, unmodified WM_GETOBJECT parameters.
        Some(unsafe { UiaReturnRawElementProvider(hwnd, wp, lp, &p) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    use windows_core::{BSTR, Interface};

    struct TestWindow(HWND);
    impl Drop for TestWindow {
        fn drop(&mut self) {
            // SAFETY: hidden, test-owned HWND created on this same thread.
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }
    fn layout() -> Layout {
        Layout {
            origin: POINT { x: 8, y: 12 },
            w: 1280.,
            h: 800.,
            sx: 1.5,
            sy: 1.5,
        }
    }
    fn head(feed: &Arc<Feed>) -> IRawElementProviderFragmentRoot {
        Root(Link {
            feed: Arc::downgrade(feed),
            id: "window".into(),
        })
        .into()
    }
    fn read_string(p: &IRawElementProviderSimple, id: UIA_PROPERTY_ID) -> Result<String> {
        // SAFETY: p is a live in-process COM provider created by this test.
        let s = unsafe { p.GetPropertyValue(id)? };
        Ok(BSTR::try_from(&s)?.to_string())
    }

    #[test]
    fn isolated_accessibility_tabs_announce_changes_not_frame_refreshes() -> Result<()> {
        let mut state = AppState::new();
        let mut ui = VeltUi::new(96)?;
        ui.resize(1280, 800, 96);
        ui.set_active_tab(ActiveTab::Processes);
        let r = |i: usize| Rect::new(96., 80. + i as f32 * 32., 200., 28.);
        for (i, a) in [
            A::SetFilter(super::super::ProcessFilter::All),
            A::SetFilter(super::super::ProcessFilter::Background),
            A::ToggleCategory(velt_core::ProcessCategory::Background),
            A::TogglePause,
            A::EndSelected,
        ]
        .into_iter()
        .enumerate()
        {
            ui.push_hit(r(i), a);
        }
        let first = ui.accessible_tree(&state, layout(), true);
        assert!(!first.node("process.end").unwrap().enabled);
        assert_eq!(first.node("sampling.pause").unwrap().checked, Some(false));
        assert!(first.new_selection(&first).is_none());
        state.filter = super::super::ProcessFilter::Background;
        state.paused = true;
        state.collapsed_categories[1] = true;
        let next = ui.accessible_tree(&state, layout(), true);
        assert_eq!(next.new_selection(&first).unwrap().id, "filter.Background");
        assert!(
            ui.accessible_tree(&state, layout(), true)
                .new_selection(&next)
                .is_none()
        );
        assert_eq!(next.node("sampling.pause").unwrap().checked, Some(true));
        assert_eq!(next.node("category.1").unwrap().expanded, Some(false));
        let feed = Arc::new(Feed {
            hwnd: 0,
            data: RwLock::new(Arc::new(next)),
        });
        let root = head(&feed);
        let pos = layout().rect(r(1));
        // SAFETY: root is a live in-process COM provider backed by feed.
        let item: IRawElementProviderSimple =
            unsafe { root.ElementProviderFromPoint(pos.left + 1., pos.top + 1.)? }.cast()?;
        assert_eq!(read_string(&item, UIA_NamePropertyId)?, "后台");
        // SAFETY: item is a live in-process COM provider queried from root.
        let is_selected = unsafe { item.GetPropertyValue(UIA_SelectionItemIsSelectedPropertyId)? };
        assert!(bool::try_from(&is_selected)?);
        // SAFETY: item is a live in-process COM provider queried from root.
        let is_focusable = unsafe { item.GetPropertyValue(UIA_IsKeyboardFocusablePropertyId)? };
        assert!(!bool::try_from(&is_focusable)?);
        Ok(())
    }

    #[test]
    fn isolated_accessibility_painted_settings_and_hunter_are_modal_scoped() -> Result<()> {
        // SAFETY: Creates a hidden popup STATIC window owned by TestWindow on this thread.
        let win = TestWindow(unsafe {
            CreateWindowExW(
                Default::default(),
                windows::core::w!("STATIC"),
                windows::core::w!("Velt isolated panels"),
                WS_POPUP,
                0,
                0,
                1280,
                800,
                None,
                None,
                None,
                None,
            )?
        });
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(super::super::RenderPreference::Software);
        ui.resize(1280, 800, 96);
        let state = AppState::new();
        ui.set_active_tab(ActiveTab::Settings);
        ui.paint(win.0, &state);
        let settings = ui.accessible_tree(&state, layout(), true);
        assert_eq!(
            settings.node("settings.section.0").unwrap().selected,
            Some(true)
        );
        assert_eq!(
            settings.node("settings.section.5").unwrap().name,
            "系统与配置"
        );
        assert!(settings.node("settings.permission.status").is_none());
        ui.set_settings_category(5);
        ui.paint(win.0, &state);
        assert_eq!(ui.permission_key(13), None);
        assert_eq!(ui.permission_key(9), Some(A::None));
        let normal = ui.accessible_tree(&state, layout(), true);
        let status = normal.node("settings.permission.status").unwrap();
        assert_eq!(status.name, "运行权限：普通用户");
        assert!(!status.focusable());
        let restart = normal.node("settings.permission.restart").unwrap();
        assert_eq!(restart.name, "以管理员身份重启 Velt");
        assert_eq!(restart.kind, UIA_ButtonControlTypeId);
        assert!(restart.focusable());
        assert_eq!(normal.focus().unwrap().id, restart.id);

        ui.palette_open = true;
        ui.palette_input = "elevate".into();
        ui.paint(win.0, &state);
        let modal = ui.accessible_tree(&state, layout(), true);
        assert!(modal.node("settings.permission.status").is_none());
        assert!(modal.node("settings.permission.restart").is_none());
        assert!(modal.node("settings.permission.default.admin").is_none());
        assert_eq!(ui.permission_key(13), None);
        let has_elevate = |ui: &VeltUi| {
            ui.palette_suggestions(&state)
                .iter()
                .any(|row| row.2 == "elevate")
        };
        assert!(has_elevate(&ui));
        ui.is_elevated = true;
        assert!(!has_elevate(&ui));
        ui.palette_open = false;
        ui.palette_input.clear();
        ui.paint(win.0, &state);
        let admin = ui.accessible_tree(&state, layout(), true);
        assert_eq!(
            admin.node("settings.permission.status").unwrap().name,
            "运行权限：管理员"
        );
        assert!(admin.node("settings.permission.restart").is_none());
        assert_eq!(
            admin
                .node("settings.permission.default.user")
                .unwrap()
                .selected,
            Some(true)
        );
        assert_eq!(ui.permission_key(9), Some(A::None));
        assert_eq!(ui.permission_key(39), Some(A::None));
        let focused = ui.accessible_tree(&state, layout(), true);
        assert_eq!(
            focused.focus().unwrap().id,
            "settings.permission.default.admin"
        );
        assert!(!ui.default_run_as_admin);
        assert_eq!(ui.permission_key(13), Some(A::SetDefaultRunAsAdmin(true)));
        ui.default_run_as_admin = true;
        ui.default_permission_pending = true;
        ui.paint(win.0, &state);
        let changed = ui.accessible_tree(&state, layout(), true);
        let selected = changed.node("settings.permission.default.admin").unwrap();
        assert_eq!(selected.selected, Some(true));
        assert!(selected.name.contains("未保存"));
        ui.is_elevated = false;
        ui.set_active_tab(ActiveTab::Hunter);
        ui.hunter_mode = super::super::HunterMode::Port;
        ui.hunter_port_input = "3210".into();
        ui.set_focused_input(FocusedInput::HunterPort);
        ui.paint(win.0, &state);
        let ports = ui.accessible_tree(&state, layout(), true);
        assert_eq!(ports.focus().unwrap().id, "hunter.port");
        assert_eq!(
            ports.node("hunter.port").unwrap().value.as_deref(),
            Some("3210")
        );
        assert!(ports.node("settings.section.0").is_none());
        ui.open_restart_explorer_confirm();
        ui.paint(win.0, &state);
        let modal = ui.accessible_tree(&state, layout(), true);
        assert!(modal.dialog);
        assert!(modal.node("hunter.port").is_none());
        Ok(())
    }

    #[test]
    fn isolated_accessibility_hidden_window_routes_and_modal_focus() -> Result<()> {
        // SAFETY: no visible window, focus switch, desktop discovery or system action.
        let win = TestWindow(unsafe {
            CreateWindowExW(
                Default::default(),
                windows::core::w!("STATIC"),
                windows::core::w!("Velt isolated accessibility"),
                WS_POPUP,
                0,
                0,
                1280,
                800,
                None,
                None,
                None,
                None,
            )?
        });
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(super::super::RenderPreference::Software);
        ui.resize(1280, 800, 96);
        let mut state = AppState::new();
        state.search_query = "演示搜索".into();
        ui.set_focused_input(FocusedInput::Search);
        ui.paint(win.0, &state);
        assert!(ui.ax_feed.is_none());
        assert!(
            ui.uia_object(win.0, WPARAM(0), LPARAM(-4), &state)
                .is_none()
        );
        assert!(
            ui.uia_object(win.0, WPARAM(0), LPARAM(UiaRootObjectId as isize), &state)
                .is_some()
        );
        let feed = ui.ax_feed.clone().unwrap();
        let root = head(&feed);
        // Hidden windows have no physical keyboard focus. Exercise the equivalent
        // foreground snapshot without moving keyboard focus on the user's PC.
        *feed.data.write().unwrap() = Arc::new(ui.accessible_tree(&state, layout(), true));
        // SAFETY: root is a live in-process COM provider backed by feed.
        let focus = unsafe { root.GetFocus()? };
        let search: IRawElementProviderSimple = focus.cast()?;
        assert_eq!(read_string(&search, UIA_NamePropertyId)?, "搜索进程");
        assert_eq!(read_string(&search, UIA_ValueValuePropertyId)?, "演示搜索");
        // SAFETY: search is a live in-process COM provider cast from focus.
        let has_focus = unsafe { search.GetPropertyValue(UIA_HasKeyboardFocusPropertyId)? };
        assert!(bool::try_from(&has_focus)?);
        // SAFETY: focus is a live in-process COM provider.
        let r = unsafe { focus.BoundingRectangle()? };
        assert!(r.width > 0. && r.height > 0.);
        // SAFETY: root is a live in-process COM provider backed by feed.
        let under: IRawElementProviderSimple =
            unsafe { root.ElementProviderFromPoint(r.left + 1., r.top + 1.)? }.cast()?;
        assert_eq!(read_string(&under, UIA_AutomationIdPropertyId)?, "search");
        // SAFETY: focus is a live in-process COM provider returning a newly allocated SAFEARRAY.
        let id = unsafe { focus.GetRuntimeId()? };
        assert!(!id.is_null());
        // SAFETY: id is a non-null SAFEARRAY allocated by GetRuntimeId above.
        unsafe { SafeArrayDestroy(id)? };
        ui.open_delete_service_confirm("仅测试".into());
        ui.paint(win.0, &state);
        *feed.data.write().unwrap() = Arc::new(ui.accessible_tree(&state, layout(), true));
        // SAFETY: search is a valid COM pointer whose backing node was removed from the tree.
        let stale_name = unsafe { search.GetPropertyValue(UIA_NamePropertyId) };
        assert_eq!(
            stale_name.err().unwrap().code().0 as u32,
            UIA_E_ELEMENTNOTAVAILABLE
        );
        // SAFETY: root is a live in-process COM provider backed by feed.
        let cancel = unsafe { root.GetFocus()? };
        assert_eq!(read_string(&cancel.cast()?, UIA_NamePropertyId)?, "取消");
        // SAFETY: cancel is a live in-process COM provider in the current dialog tree.
        let sibling = unsafe { cancel.Navigate(NavigateDirection_NextSibling)? };
        assert_eq!(
            read_string(&sibling.cast()?, UIA_NamePropertyId)?,
            "确认删除"
        );
        assert_eq!(feed.data.read().unwrap().nodes.len(), 2);
        // SAFETY: cancel is a live in-process COM provider; read-only SetFocus returns an error.
        let set_focus = unsafe { cancel.SetFocus() };
        assert!(set_focus.is_err());
        ui.overlay_key(9, false);
        *feed.data.write().unwrap() = Arc::new(ui.accessible_tree(&state, layout(), true));
        // SAFETY: root is a live in-process COM provider backed by feed.
        let selected = unsafe { root.GetFocus()? };
        assert_eq!(
            read_string(&selected.cast()?, UIA_NamePropertyId)?,
            "确认删除"
        );
        ui.cancel_delete_confirm();
        assert_eq!(ui.focused_input, FocusedInput::Search);
        ui.open_restart_explorer_confirm();
        ui.paint(win.0, &state);
        for _ in 0..2 {
            let tree = ui.accessible_tree(&state, layout(), true);
            assert_eq!(tree.nodes.len(), 2);
            assert_eq!(tree.nodes.iter().filter(|n| n.focused).count(), 1);
            ui.overlay_key(9, false);
        }
        ui.restart_explorer_modal_open = false;
        ui.col_picker_open = true;
        ui.paint(win.0, &state);
        for i in 0..ui.stop_count(Layer::Picker) {
            assert_eq!(ui.focused_stop(Layer::Picker), i);
            assert!(ui.focused_hit(Layer::Picker).is_some());
            let tree = ui.accessible_tree(&state, layout(), true);
            assert_eq!(tree.nodes.len(), ui.stop_count(Layer::Picker));
            assert_eq!(tree.nodes.iter().filter(|n| n.focused).count(), 1);
            ui.overlay_key(9, false);
        }
        ui.col_picker_open = false;
        ui.context_menu.open = true;
        ui.menu_progress = 1.;
        ui.context_menu.items = vec![
            super::super::ContextMenuItem::action("不可用", "", false, false, false, A::None),
            super::super::ContextMenuItem::submenu(
                "选项",
                true,
                false,
                vec![super::super::ContextMenuItem::action(
                    "子项",
                    "",
                    true,
                    false,
                    false,
                    A::OpenPalette,
                )],
            ),
        ];
        ui.overlay_key(0x28, false);
        ui.overlay_key(0x27, false);
        ui.paint(win.0, &state);
        let tree = ui.accessible_tree(&state, layout(), true);
        assert_eq!(tree.focus().unwrap().name, "子项");
        assert_eq!(tree.nodes[1].expanded, Some(true));
        assert!(!tree.nodes[0].enabled);
        assert!(tree.nodes.iter().all(|n| n.id.starts_with("menu.")));
        drop(feed);
        drop(ui);
        // SAFETY: root is a valid COM pointer whose weak feed has expired and returns an error.
        let expired = unsafe { root.GetFocus() };
        assert!(expired.is_err());
        Ok(())
    }

    #[test]
    fn isolated_accessibility_virtual_rows_follow_pid_and_creation_time() -> Result<()> {
        let make_proc = |pid: u32, cpu: f32| velt_core::ProcessSample {
            pid,
            ppid: 4,
            name: format!("proc-{pid}.exe"),
            group: velt_core::ProcessGroup::Background,
            cpu_percent: cpu,
            private_working_set: 1024,
            working_set_size: 0,
            disk_bytes_per_sec: 0,
            net_bps: 0,
            threads: 2,
            handles: 10,
            priority_base: 8,
            is_suspended: false,
            session_id: 1,
            commit_bytes: 1024,
            kernel_percent: 0.0,
            user_percent: cpu,
            read_total_bytes: 0,
            write_total_bytes: 0,
            create_time: pid as i64 * 10,
            exe_path: Arc::from(""),
            file_description: Arc::from(""),
            window_title: String::new(),
            subprocess_role: None,
            semantic_tag: velt_core::SemanticTag::None,
            user: Arc::from("User"),
            arch: "x64".to_owned(),
            integrity: "中".to_owned(),
            is_efficiency_mode: false,
            is_hung: false,
            has_visible_window: false,
            category: velt_core::ProcessCategory::Background,
            gpu_percent: 0.0,
            context_switches: 0,
            hard_faults: 0,
            paged_pool_bytes: 0,
            non_paged_pool_bytes: 0,
            gpu_dedicated_bytes: 0,
            gpu_shared_bytes: 0,
            command_line: Arc::from(""),
            file_version: Arc::from(""),
            webview_host_name: Arc::from(""),
            webview_host_exe_path: Arc::from(""),
        };

        let mut state = AppState::new();
        let mut ui = VeltUi::new(96)?;
        ui.set_active_tab(ActiveTab::Processes);
        state.apply_snapshot(Arc::new(velt_core::SystemSnapshot {
            timestamp_ms: 1_000,
            summary: Default::default(),
            processes: vec![make_proc(1011, 20.), make_proc(1012, 10.)],
            ports: vec![],
        }));
        state.select_process(1011);
        ui.prepare_process_items(&state);
        ui.push_hit(
            Rect::new(90., 100., 650., 34.),
            A::SelectProcess(1011, 10110),
        );
        let tree = ui.accessible_tree(&state, layout(), true);
        let selected = tree.focus().unwrap();
        assert_eq!(selected.id, "process.1011.10110");
        assert_eq!(selected.selected, Some(true));
        assert!(selected.name.contains("proc-1011.exe"));
        let feed = Arc::new(Feed {
            hwnd: 0,
            data: RwLock::new(Arc::new(tree)),
        });
        // SAFETY: head(&feed) is a live in-process COM provider backed by feed.
        let p = unsafe { head(&feed).GetFocus()? };
        ui.hit_regions.clear();
        let mut replacement = make_proc(1011, 17.);
        replacement.create_time = 10119;
        state.apply_snapshot(Arc::new(velt_core::SystemSnapshot {
            timestamp_ms: 2_000,
            summary: Default::default(),
            processes: vec![replacement],
            ports: vec![],
        }));
        ui.prepare_process_items(&state);
        ui.push_hit(
            Rect::new(90., 128., 650., 34.),
            A::SelectProcess(1011, 10119),
        );
        *feed.data.write().unwrap() = Arc::new(ui.accessible_tree(&state, layout(), true));
        // SAFETY: p is a valid COM pointer whose old process creation_time is no longer present.
        let stale_rect = unsafe { p.BoundingRectangle() };
        assert!(stale_rect.is_err());
        assert!(
            feed.data
                .read()
                .unwrap()
                .node("process.1011.10119")
                .is_some()
        );
        Ok(())
    }
}
