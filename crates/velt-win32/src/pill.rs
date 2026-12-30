//! Win32 floating pill window management, monitor edge snapping, and taskbar docking.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Instant;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_BORDER_COLOR, DWMWA_CLOAKED, DWMWA_COLOR_NONE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmGetWindowAttribute,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, CreateRoundRectRgn, DeleteObject, EndPaint, GetMonitorInfoW,
    HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
    PAINTSTRUCT, SetWindowRgn,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation, HWINEVENTHOOK, IUIAutomation, SetWinEventHook, TreeScope_Descendants,
    UIA_ButtonControlTypeId, UIA_ControlTypePropertyId, UIA_ListItemControlTypeId, UnhookWinEvent,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETTASKBARPOS, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW,
    DestroyWindow, EVENT_SYSTEM_CAPTUREEND, EVENT_SYSTEM_CAPTURESTART, EVENT_SYSTEM_FOREGROUND,
    FindWindowExW, FindWindowW, GW_HWNDPREV, GWL_EXSTYLE, GWL_STYLE, GWLP_USERDATA, GetClassNameW,
    GetClientRect, GetCursorPos, GetForegroundWindow, GetShellWindow, GetWindow, GetWindowLongPtrW,
    GetWindowRect, GetWindowThreadProcessId, HWND_TOPMOST, IDC_ARROW, IsIconic, IsWindow,
    IsWindowVisible, LWA_ALPHA, LoadCursorW, SIZE_MINIMIZED, SW_HIDE, SW_SHOWNOACTIVATE,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, ShowWindow, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_CANCELMODE, WM_CAPTURECHANGED, WM_CREATE, WM_DESTROY,
    WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_SIZE, WNDCLASSEXW, WS_CAPTION,
    WS_CLIPCHILDREN, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP, WS_THICKFRAME,
};
use windows_core::{PCWSTR, w};

use crate::{restore_from_tray, to_wide};

const SNAP_THRESHOLD_PX: i32 = 18;
const TASKBAR_GAP: i32 = 8;
const WM_MOUSELEAVE: u32 = 0x02A3;

pub trait PillHandler: 'static {
    fn on_pill_paint(&mut self, hwnd: HWND);
    fn take_pill_retry_paint(&mut self) -> bool {
        false
    }
    fn on_pill_size(&mut self, _hwnd: HWND, _width: u32, _height: u32) {}
    fn on_pill_dpi_changed(&mut self, hwnd: HWND, dpi: u32);
    fn on_pill_double_click(&mut self);
    fn on_pill_moved(&mut self, x: i32, y: i32);
    fn on_pill_right_click(&mut self, hwnd: HWND);
    fn on_pill_hover(&mut self, _hwnd: HWND, _lx: f32, _ly: f32) {}
    fn on_pill_mouse_leave(&mut self, _hwnd: HWND) {}
    fn on_pill_quick_action(&mut self, _lx: f32, _ly: f32) -> bool {
        false
    }
    fn is_pill_locked(&self) -> bool;
    fn pill_input_blocked(&self) -> bool {
        false
    }
    fn pill_snap_edge(&self) -> bool {
        true
    }
    fn on_pill_workarea_changed(&mut self, _hwnd: HWND) {}
}

struct PillState {
    handler: RefCell<Box<dyn PillHandler>>,
    dpi: Cell<u32>,
    dragging: Cell<bool>,
    moved_during_drag: Cell<bool>,
    tracking_leave: Cell<bool>,
    drag_start_cursor: Cell<POINT>,
    drag_start_win: Cell<POINT>,
    destroyed: Cell<bool>,
    deferred_repaint: Cell<bool>,
    pending_dpi: Cell<Option<u32>>,
    pending_size: Cell<Option<(u32, u32)>>,
}

impl PillState {
    fn try_with_handler<R>(&self, f: impl FnOnce(&mut dyn PillHandler) -> R) -> Option<R> {
        if self.destroyed.get() {
            return None;
        }
        let Ok(mut handler) = self.handler.try_borrow_mut() else {
            return None;
        };
        Some(f(handler.as_mut()))
    }

    fn input_blocked(&self) -> bool {
        self.handler
            .try_borrow()
            .map_or(true, |h| h.pill_input_blocked())
    }

    fn cancel_drag(&self) -> bool {
        if !self.dragging.replace(false) {
            return false;
        }
        // SAFETY: The Win32 widget acquired capture when this drag began.
        unsafe {
            let _ = ReleaseCapture();
        }
        true
    }

    fn flush_updates(&self, hwnd: HWND) {
        self.try_with_handler(|h| {
            if let Some(dpi) = self.pending_dpi.take() {
                h.on_pill_dpi_changed(hwnd, dpi);
            }
            if !self.destroyed.get()
                && let Some((w, hgt)) = self.pending_size.take()
            {
                h.on_pill_size(hwnd, w, hgt);
            }
        });
    }

    fn with_handler(&self, hwnd: HWND, f: impl FnOnce(&mut dyn PillHandler)) {
        self.try_with_handler(f);
        self.flush_updates(hwnd);
        if !self.destroyed.get()
            && self.handler.try_borrow_mut().is_ok()
            && self.deferred_repaint.replace(false)
        {
            super::invalidate(hwnd);
        }
    }
}

fn clamp_pos_to_nearest_monitor(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    // The saved top-left corner selects the display. A wider style must not
    // select a neighbour just because most of the new rectangle overlaps it.
    // SAFETY: MonitorFromPoint and GetMonitorInfoW use initialized stack data.
    unsafe {
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return default_pill_pos(w, h);
        }
        let work = mi.rcWork;
        let max_x = (work.right - w).max(work.left);
        let max_y = (work.bottom - h).max(work.top);
        (x.clamp(work.left, max_x), y.clamp(work.top, max_y))
    }
}

pub fn create_pill_window<P: PillHandler>(
    width: i32,
    height: i32,
    pos: Option<(i32, i32)>,
    opacity_pct: u8,
    handler: P,
) -> windows_core::Result<HWND> {
    // SAFETY: Registers the pill window class and creates a layered topmost tool window on the UI thread.
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let class_name = to_wide("VeltFloatingPillClass");
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(pill_wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        crate::register_window_class(&wc)?;

        let (x, y) = match pos {
            Some((px, py)) => clamp_pos_to_nearest_monitor(px, py, width, height),
            None => default_pill_pos(width, height),
        };
        let state = Rc::new(PillState {
            handler: RefCell::new(Box::new(handler)),
            dpi: Cell::new(96),
            dragging: Cell::new(false),
            moved_during_drag: Cell::new(false),
            tracking_leave: Cell::new(false),
            drag_start_cursor: Cell::new(POINT::default()),
            drag_start_win: Cell::new(POINT::default()),
            destroyed: Cell::new(false),
            deferred_repaint: Cell::new(false),
            pending_dpi: Cell::new(None),
            pending_size: Cell::new(None),
        });
        let state_ptr = Rc::as_ptr(&state);

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            PCWSTR(class_name.as_ptr()),
            w!("Velt Monitor"),
            WS_POPUP | WS_CLIPCHILDREN,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinstance.into()),
            Some(state_ptr as *const c_void),
        )?;

        set_pill_opacity(hwnd, opacity_pct);

        let dpi = GetDpiForWindow(hwnd);
        if !state.destroyed.get() {
            let st = &state;
            if dpi > 0 {
                st.dpi.set(dpi);
                st.with_handler(hwnd, |h| h.on_pill_dpi_changed(hwnd, dpi));
            }
            let mut client = RECT::default();
            if GetClientRect(hwnd, &mut client).is_ok() {
                let cw = (client.right - client.left).max(0) as u32;
                let ch = (client.bottom - client.top).max(0) as u32;
                if cw > 0 && ch > 0 {
                    st.with_handler(hwnd, |h| h.on_pill_size(hwnd, cw, ch));
                }
            }
        }

        if state.destroyed.get() {
            return Err(windows::Win32::Foundation::ERROR_INVALID_WINDOW_HANDLE.into());
        }
        let corner: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_DONOTROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const c_void,
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        let no_border: u32 = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &no_border as *const _ as *const c_void,
            size_of::<u32>() as u32,
        );
        apply_pill_region(hwnd, width, height, height / 2);

        Ok(hwnd)
    }
}

thread_local! {
    static PILL_REGION_CACHE: RefCell<Vec<(isize, [i32; 6])>> = const { RefCell::new(Vec::new()) };
}

pub fn apply_pill_region(hwnd: HWND, width: i32, height: i32, radius_px: i32) {
    // Use the actual HWND dimensions: DPI changes can adjust the requested size.
    let mut rect = RECT::default();
    // SAFETY: hwnd is a live pill window and rect is writable on this thread.
    let actual = unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok();
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    let (w, h) = if actual && w > 0 && h > 0 {
        (w, h)
    } else {
        (width, height)
    };
    apply_pill_region_inner(hwnd, 0, 0, w, h, radius_px, false);
}

/// Clip the enlarged floating HWND to the animated shell, including hit testing.
/// Only its region changes during the morph; its window rectangle stays fixed.
pub fn apply_animated_pill_region(hwnd: HWND, x: i32, y: i32, w: i32, h: i32, radius_px: i32) {
    apply_pill_region_inner(hwnd, x, y, w, h, radius_px, true);
}

fn apply_pill_region_inner(hwnd: HWND, x: i32, y: i32, w: i32, h: i32, radius_px: i32, clip: bool) {
    if w <= 0 || h <= 0 {
        return;
    }
    let diameter = (radius_px * 2).clamp(0, w.min(h));
    let region = [x, y, w, h, diameter, i32::from(clip && diameter == 0)];
    let key = (hwnd.0 as isize, region);
    if PILL_REGION_CACHE.with(|cache| cache.borrow().contains(&key)) {
        return;
    }
    // SAFETY: SetWindowRgn takes ownership only on success. The bounds are in window pixels.
    let applied = unsafe {
        if diameter == 0 && !clip {
            SetWindowRgn(hwnd, None, true) != 0
        } else {
            // GDI omits the terminal pixel of a rounded rectangle. Keep the
            // region bounds aligned to the Direct2D shell on the right/bottom.
            let rgn =
                CreateRoundRectRgn(x, y, x + w + 1, y + h + 1, diameter.max(1), diameter.max(1));
            if rgn.is_invalid() {
                false
            } else if SetWindowRgn(hwnd, Some(rgn), true) == 0 {
                let _ = DeleteObject(rgn.into());
                false
            } else {
                true
            }
        }
    };
    if applied {
        PILL_REGION_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if let Some(slot) = cache.iter_mut().find(|entry| entry.0 == key.0) {
                *slot = key;
            } else {
                cache.push(key);
            }
        });
    }
}

/// Current monitor's work area used by floating-widget anchoring.
pub fn pill_work_area(hwnd: HWND) -> Option<RECT> {
    // SAFETY: Reads only the monitor work area of the live HWND.
    unsafe {
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(mon, &mut mi).as_bool().then_some(mi.rcWork)
    }
}
pub fn set_pill_opacity(hwnd: HWND, opacity_pct: u8) {
    let pct = opacity_pct.clamp(40, 100);
    let alpha = ((pct as u32 * 255) / 100) as u8;
    // SAFETY: hwnd is created with WS_EX_LAYERED; LWA_ALPHA updates window alpha cleanly.
    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
    }
}

pub fn set_pill_click_through(hwnd: HWND, click_through: bool) {
    // SAFETY: hwnd is a valid pill window handle; toggles WS_EX_TRANSPARENT on GWL_EXSTYLE.
    unsafe {
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let transparent_bit = WS_EX_TRANSPARENT.0 as isize;
        let next_style = if click_through {
            ex_style | transparent_bit
        } else {
            ex_style & !transparent_bit
        };
        if next_style != ex_style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_style);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

pub fn set_pill_visible(hwnd: HWND, visible: bool) {
    // SAFETY: hwnd is a valid pill window handle on the UI thread.
    unsafe {
        let currently_visible = IsWindowVisible(hwnd).as_bool();
        // Minimized tool windows still have WS_VISIBLE, but aren't on the desktop.
        if visible && (!currently_visible || IsIconic(hwnd).as_bool()) {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        } else if !visible && currently_visible {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

pub fn destroy_pill_window(hwnd: HWND) {
    PILL_REGION_CACHE.with(|cache| {
        cache
            .borrow_mut()
            .retain(|entry| entry.0 != hwnd.0 as isize);
    });
    // SAFETY: hwnd is checked non-invalid and destroyed on its owning UI thread.
    unsafe {
        if !hwnd.is_invalid() {
            let _ = DestroyWindow(hwnd);
        }
    }
}

pub fn resize_pill_window(hwnd: HWND, width: i32, height: i32) {
    // SAFETY: hwnd is a valid pill window handle on the UI thread.
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            width,
            height,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TaskbarDockSide {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TaskbarEdge {
    Left,
    Top,
    Right,
    #[default]
    Bottom,
}

impl TaskbarEdge {
    pub const fn is_vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    pub const fn from_appbar_edge(edge: u32) -> Self {
        match edge {
            ABE_LEFT => Self::Left,
            ABE_TOP => Self::Top,
            ABE_RIGHT => Self::Right,
            ABE_BOTTOM => Self::Bottom,
            _ => Self::Bottom,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TaskbarWindowEntry {
    hwnd: HWND,
    is_shell_tray: bool,
    primary_monitor: bool,
    left: i32,
    top: i32,
}

impl TaskbarWindowEntry {
    const fn is_primary(self) -> bool {
        self.is_shell_tray || self.primary_monitor
    }

    const fn sort_key(self) -> (bool, bool, i32, i32) {
        (
            !self.is_shell_tray,
            !self.primary_monitor,
            self.left,
            self.top,
        )
    }
}

fn push_taskbar_window_entry(
    entries: &mut Vec<TaskbarWindowEntry>,
    hwnd: HWND,
    is_shell_tray: bool,
) {
    if hwnd.is_invalid() || entries.iter().any(|e| e.hwnd == hwnd) {
        return;
    }
    // SAFETY: hwnd is a live top-level taskbar handle; visibility/rect/monitor queries are read-only.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return;
        }
        let mut rc = RECT::default();
        if GetWindowRect(hwnd, &mut rc).is_err() || rc.right <= rc.left || rc.bottom <= rc.top {
            return;
        }
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            entries.push(TaskbarWindowEntry {
                hwnd,
                is_shell_tray,
                primary_monitor: (mi.dwFlags & 1) != 0,
                left: mi.rcMonitor.left,
                top: mi.rcMonitor.top,
            });
        }
    }
}

/// Enumerates top-level taskbar windows by exact class via `FindWindowExW`.
/// Unlike `EnumWindows`, `FindWindowExW` still locates `Shell_TrayWnd` and
/// `Shell_SecondaryTrayWnd` when Windows 11 temporarily elevates a taskbar into
/// an immersive Z-order band (e.g. while Start Menu / Search is opened).
fn collect_taskbar_windows_by_class(
    class_name: PCWSTR,
    is_shell_tray: bool,
    entries: &mut Vec<TaskbarWindowEntry>,
) {
    let mut after: Option<HWND> = None;
    for _ in 0..32 {
        // SAFETY: class_name is a static NUL-terminated UTF-16 class name; enumerates top-level matches.
        let Ok(next) = (unsafe { FindWindowExW(None, after, class_name, PCWSTR::null()) }) else {
            break;
        };
        if next.is_invalid() || after == Some(next) {
            break;
        }
        push_taskbar_window_entry(entries, next, is_shell_tray);
        after = Some(next);
    }
}

fn collect_taskbar_window_entries() -> Vec<TaskbarWindowEntry> {
    let mut entries: Vec<TaskbarWindowEntry> = Vec::new();
    collect_taskbar_windows_by_class(w!("Shell_TrayWnd"), true, &mut entries);
    collect_taskbar_windows_by_class(w!("Shell_SecondaryTrayWnd"), false, &mut entries);
    entries.sort_by_key(|e| e.sort_key());
    entries
}

fn select_taskbar_window(entries: &mut [TaskbarWindowEntry], monitor: u8) -> Option<HWND> {
    entries.sort_by_key(|e| e.sort_key());
    if monitor == 0 {
        // Primary slot must never silently jump onto a secondary taskbar if the
        // primary taskbar is momentarily unavailable.
        return entries.iter().find(|e| e.is_primary()).map(|e| e.hwnd);
    }
    entries
        .get(monitor as usize)
        .or_else(|| entries.first())
        .map(|e| e.hwnd)
}

fn sorted_taskbar_windows() -> Vec<HWND> {
    collect_taskbar_window_entries()
        .into_iter()
        .map(|e| e.hwnd)
        .collect()
}

pub fn taskbar_window_for_monitor(monitor: u8) -> Option<HWND> {
    let mut entries = collect_taskbar_window_entries();
    select_taskbar_window(&mut entries, monitor)
}

/// Number of active monitor taskbars (primary + enabled secondary monitors).
pub fn taskbar_monitor_count() -> u8 {
    sorted_taskbar_windows().len().clamp(1, u8::MAX as usize) as u8
}

fn query_taskbar_edge_for(tray: HWND) -> TaskbarEdge {
    let mut rc = RECT::default();
    // SAFETY: tray is a live taskbar window; rc/mi are writable stack structs.
    unsafe {
        if GetWindowRect(tray, &mut rc).is_err() {
            return TaskbarEdge::Bottom;
        }
        let mon = MonitorFromWindow(tray, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mon_rect = if GetMonitorInfoW(mon, &mut mi).as_bool() {
            mi.rcMonitor
        } else {
            return TaskbarEdge::Bottom;
        };
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        if w >= h {
            if rc.top <= mon_rect.top {
                TaskbarEdge::Top
            } else {
                TaskbarEdge::Bottom
            }
        } else if rc.left <= mon_rect.left {
            TaskbarEdge::Left
        } else {
            TaskbarEdge::Right
        }
    }
}

pub fn query_taskbar_edge_on(monitor: u8) -> TaskbarEdge {
    if let Some(tray) = taskbar_window_for_monitor(monitor) {
        return query_taskbar_edge_for(tray);
    }
    query_taskbar_edge()
}

pub fn query_taskbar_edge() -> TaskbarEdge {
    let mut abd = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        ..Default::default()
    };
    // SAFETY: abd has cbSize initialized for SHAppBarMessage(ABM_GETTASKBARPOS).
    let ok = unsafe { SHAppBarMessage(ABM_GETTASKBARPOS, &mut abd) } != 0;
    if ok {
        return TaskbarEdge::from_appbar_edge(abd.uEdge);
    }
    if let Some(geom) = query_taskbar_geometry() {
        let w = geom.tray_rect.right - geom.tray_rect.left;
        let h = geom.tray_rect.bottom - geom.tray_rect.top;
        if w < h {
            return if geom.tray_rect.left <= 0 {
                TaskbarEdge::Left
            } else {
                TaskbarEdge::Right
            };
        }
    }
    TaskbarEdge::Bottom
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskbarGeometry {
    pub tray_rect: RECT,
    pub notify_rect: RECT,
    /// Sorted, disjoint occupied ranges along the taskbar's long axis.
    pub occupied_intervals: Arc<[Range<i32>]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarDockLayout {
    Single {
        rect: (i32, i32, i32, i32),
    },
    Split {
        left: (i32, i32, i32, i32),
        right: (i32, i32, i32, i32),
    },
}

/// Places docked pills in free horizontal or vertical slots outside task buttons and notifications.
pub fn compute_taskbar_dock_layout(
    geom: &TaskbarGeometry,
    full_w: i32,
    full_h: i32,
    split_sizes: Option<((i32, i32), (i32, i32))>,
    preferred_side: TaskbarDockSide,
) -> Option<TaskbarDockLayout> {
    let tray_w = geom.tray_rect.right - geom.tray_rect.left;
    let tray_h = geom.tray_rect.bottom - geom.tray_rect.top;
    if tray_w <= 8 || tray_h <= 8 || full_w <= 0 || full_h <= 0 {
        return None;
    }
    let vertical = tray_h > tray_w;
    let full_len = if vertical { full_h } else { full_w };
    let min_len = if vertical { 44 } else { 48 };
    let slots = taskbar_free_slots(geom);
    let place = |slot: Range<i32>, w: i32, h: i32, side: TaskbarDockSide| {
        if vertical {
            let w = w.min(tray_w - 6);
            let h = h.min(slot.end - slot.start);
            let x = geom.tray_rect.left + (tray_w - w) / 2;
            (x, align_in_slot(&slot, h, side), w, h)
        } else {
            let w = w.min(slot.end - slot.start);
            let h = h.min(tray_h - 8);
            let y = geom.tray_rect.top + (tray_h - h) / 2;
            (align_in_slot(&slot, w, side), y, w, h)
        }
    };

    // Choose the side before sizing; a wider gap must not pull the pill across task buttons.
    // If a custom toolbar or crowded taskbar leaves no 48px slot, still surface
    // the status bar in the widest available slot instead of hiding it entirely.
    let slot = select_taskbar_slot(slots.clone(), full_len.min(min_len), preferred_side).or_else(
        || {
            slots
                .clone()
                .filter(|slot| slot.end - slot.start >= 24)
                .max_by_key(|slot| slot.end - slot.start)
        },
    )?;
    if select_taskbar_slot(slots.clone(), full_len, preferred_side).is_some() {
        return Some(TaskbarDockLayout::Single {
            rect: place(slot, full_w, full_h, preferred_side),
        });
    }

    if let Some(((lw, lh), (rw, rh))) = split_sizes
        && lw > 0
        && lh > 0
        && rw > 0
        && rh > 0
    {
        let mut candidates = slots
            .clone()
            .filter(|slot| slot.end - slot.start >= min_len);
        if let (Some(left), Some(right)) = (candidates.next(), candidates.next_back()) {
            return Some(TaskbarDockLayout::Split {
                left: place(left, lw, lh, TaskbarDockSide::Left),
                right: place(right, rw, rh, TaskbarDockSide::Right),
            });
        }
    }

    Some(TaskbarDockLayout::Single {
        rect: place(slot, full_w, full_h, preferred_side),
    })
}

fn taskbar_axis(rect: RECT, vertical: bool) -> Range<i32> {
    if vertical {
        rect.top..rect.bottom
    } else {
        rect.left..rect.right
    }
}

fn taskbar_free_slots(
    geom: &TaskbarGeometry,
) -> impl DoubleEndedIterator<Item = Range<i32>> + Clone + '_ {
    let vertical =
        geom.tray_rect.bottom - geom.tray_rect.top > geom.tray_rect.right - geom.tray_rect.left;
    let tray = taskbar_axis(geom.tray_rect, vertical);
    let notify = taskbar_axis(geom.notify_rect, vertical);
    let start = tray.start + TASKBAR_GAP;
    let end = notify.start.min(tray.end) - TASKBAR_GAP;
    (0..=geom.occupied_intervals.len()).filter_map(move |i| {
        let slot_start = i
            .checked_sub(1)
            .and_then(|prev| geom.occupied_intervals.get(prev))
            .map_or(start, |occupied| {
                occupied.end.saturating_add(TASKBAR_GAP).max(start)
            });
        let slot_end = geom.occupied_intervals.get(i).map_or(end, |occupied| {
            occupied.start.saturating_sub(TASKBAR_GAP).min(end)
        });
        (slot_start < slot_end).then_some(slot_start..slot_end)
    })
}

fn select_taskbar_slot(
    mut slots: impl DoubleEndedIterator<Item = Range<i32>>,
    required: i32,
    side: TaskbarDockSide,
) -> Option<Range<i32>> {
    let fits = |slot: &Range<i32>| slot.end - slot.start >= required;
    match side {
        TaskbarDockSide::Left => slots.find(fits),
        TaskbarDockSide::Center => slots.filter(fits).max_by_key(|s| s.end - s.start),
        TaskbarDockSide::Right => slots.rfind(fits),
    }
}

fn align_in_slot(slot: &Range<i32>, width: i32, side: TaskbarDockSide) -> i32 {
    match side {
        TaskbarDockSide::Left => slot.start,
        TaskbarDockSide::Center => slot.start + ((slot.end - slot.start - width) / 2).max(0),
        TaskbarDockSide::Right => slot.end - width,
    }
}

fn merge_taskbar_intervals(intervals: &mut Vec<Range<i32>>) {
    intervals.sort_unstable_by_key(|r| r.start);
    let mut count = 0;
    for i in 0..intervals.len() {
        if count > 0 && intervals[i].start < intervals[count - 1].end.saturating_add(TASKBAR_GAP) {
            intervals[count - 1].end = intervals[count - 1].end.max(intervals[i].end);
        } else {
            intervals[count] = intervals[i].clone();
            count += 1;
        }
    }
    intervals.truncate(count);
}

struct ComGuard(bool);
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Matches a successful CoInitializeEx on the current thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn query_taskbar_uia_intervals_with(
    uia: &IUIAutomation,
    tray_hwnd: HWND,
    tray_rect: RECT,
    notify_rc: &mut RECT,
) -> Option<Vec<Range<i32>>> {
    // SAFETY: tray_hwnd is a valid Shell_TrayWnd window handle.
    let root = unsafe { uia.ElementFromHandle(tray_hwnd) }.ok()?;
    let cond_val = VARIANT::from(UIA_ButtonControlTypeId.0);
    // SAFETY: UIA_ControlTypePropertyId and cond_val specify button control type.
    let cond = unsafe { uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &cond_val) }.ok()?;
    // SAFETY: both conditions are valid COM interfaces, combined for Win10 and Win11 providers.
    let cond = unsafe {
        let item = uia
            .CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_ListItemControlTypeId.0),
            )
            .ok()?;
        uia.CreateOrCondition(&cond, &item)
    }
    .ok()?;
    // SAFETY: Queries interactive descendants of Shell_TrayWnd.
    let arr = unsafe { root.FindAll(TreeScope_Descendants, &cond) }.ok()?;
    // SAFETY: arr is a valid IUIAutomationElementArray.
    let len = unsafe { arr.Length() }.ok()?;

    let mut controls = Vec::new();
    for i in 0..len {
        // SAFETY: i < len.
        let Ok(el) = (unsafe { arr.GetElement(i) }) else {
            continue;
        };
        // SAFETY: el is a valid automation element.
        let Ok(rect) = (unsafe { el.CurrentBoundingRectangle() }) else {
            continue;
        };
        let Some(rect) = intersect_rect(rect, tray_rect) else {
            continue;
        };
        // SAFETY: el is a live automation element; offscreen items do not occupy taskbar space.
        if unsafe { el.CurrentIsOffscreen() }.map_or(true, |v| v.as_bool()) {
            continue;
        }
        // SAFETY: el is a valid automation element.
        let cls = unsafe { el.CurrentClassName() }
            .map(|s| s.to_string())
            .unwrap_or_default();
        // SAFETY: el is a valid automation element.
        let aid = unsafe { el.CurrentAutomationId() }
            .map(|s| s.to_string())
            .unwrap_or_default();

        let is_notify = cls.starts_with("SystemTray.")
            || aid == "SystemTrayIcon"
            || aid == "NotifyItemIcon"
            || aid == "SystemTrayChevronButton"
            || aid == "SystemTray.ShowHiddenIconsButton";
        // Win10 task buttons lack Win11 class names and Appid automation IDs.
        controls.push((rect, is_notify));
    }
    taskbar_control_intervals(tray_rect, notify_rc, &controls)
}

fn taskbar_control_intervals(
    tray: RECT,
    notify: &mut RECT,
    controls: &[(RECT, bool)],
) -> Option<Vec<Range<i32>>> {
    let vertical = tray.bottom - tray.top > tray.right - tray.left;
    let clipped: Vec<(Range<i32>, bool)> = controls
        .iter()
        .filter_map(|&(rect, is_notify)| {
            let rect = intersect_rect(rect, tray)?;
            let range = taskbar_axis(rect, vertical);
            (range.start < range.end).then_some((range, is_notify))
        })
        .collect();

    // Exclude wide XAML host containers that strictly wrap multiple leaf controls.
    let leaf_controls: Vec<(Range<i32>, bool)> = clipped
        .iter()
        .enumerate()
        .filter(|&(idx, (outer, _))| {
            let enclosed = clipped
                .iter()
                .enumerate()
                .filter(|&(j, (inner, _))| {
                    j != idx
                        && outer.start <= inner.start
                        && outer.end >= inner.end
                        && (outer.end - outer.start) > (inner.end - inner.start)
                })
                .count();
            enclosed < 2
        })
        .map(|(_, item)| item.clone())
        .collect();

    // When UIA reports visible notification controls, trust their actual leading edge
    // instead of letting a stale/over-wide Win32 TrayNotifyWnd seed swallow free space.
    let measured_notify_start = leaf_controls
        .iter()
        .filter(|(_, is_notify)| *is_notify)
        .map(|(range, _)| range.start)
        .min();
    if let Some(start) = measured_notify_start {
        if vertical {
            notify.top = start;
        } else {
            notify.left = start;
        }
    }

    let boundary = taskbar_axis(*notify, vertical).start;
    let mut intervals: Vec<_> = leaf_controls
        .into_iter()
        .filter(|(_, is_notify)| !*is_notify)
        .filter_map(|(mut interval, _)| {
            interval.end = interval.end.min(boundary);
            (interval.start < interval.end).then_some(interval)
        })
        .collect();
    merge_taskbar_intervals(&mut intervals);
    (!intervals.is_empty()).then_some(intervals)
}

/// A blocked external provider cannot be cancelled safely. Quarantine its
/// result and allow one replacement, never an unlimited chain of workers.
#[derive(Default)]
struct UiaRequests {
    revision: u64,
    active: Option<(u64, Instant)>,
    running: u8,
}
impl UiaRequests {
    fn invalidate(&mut self) {
        self.active = None;
    }
    fn begin(&mut self, now: Instant) -> Option<u64> {
        if self.active.is_some() || self.running >= 2 {
            return None;
        }
        self.revision = self.revision.wrapping_add(1);
        self.active = Some((self.revision, now));
        self.running += 1;
        Some(self.revision)
    }
    fn expire(&mut self, now: Instant) -> bool {
        if self
            .active
            .is_some_and(|(_, start)| now.saturating_duration_since(start).as_secs() >= 4)
        {
            self.invalidate();
            true
        } else {
            false
        }
    }
    fn finish(&mut self, id: u64, now: Instant) -> bool {
        self.running = self.running.saturating_sub(1);
        if self.active.is_some_and(|(active, start)| {
            active == id && now.saturating_duration_since(start).as_secs() < 4
        }) {
            self.active = None;
            true
        } else {
            false
        }
    }
}

#[derive(Default)]
struct TaskbarUiaCache {
    tray_hwnd: isize,
    tray_rect: RECT,
    notify_seed: RECT,
    legacy_task_list: Option<RECT>,
    last_query: Option<Instant>,
    requests: UiaRequests,
    result: Option<(Arc<[Range<i32>]>, RECT)>,
}

static TASKBAR_UIA_CACHE: Mutex<TaskbarUiaCache> = Mutex::new(TaskbarUiaCache {
    tray_hwnd: 0,
    tray_rect: RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    },
    notify_seed: RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    },
    legacy_task_list: None,
    last_query: None,
    requests: UiaRequests {
        revision: 0,
        active: None,
        running: 0,
    },
    result: None,
});

#[derive(Clone, Copy)]
struct UiaJob {
    id: u64,
    tray_raw: isize,
    tray_rect: RECT,
    notify_seed: RECT,
    legacy_task_list: Option<RECT>,
}

struct UiaWorkerState {
    pending: Option<UiaJob>,
    busy: bool,
    alive: bool,
}

struct UiaWorkerSlot {
    state: Mutex<UiaWorkerState>,
    cv: Condvar,
}

#[derive(Default)]
struct UiaWorkerPool {
    workers: Vec<Arc<UiaWorkerSlot>>,
}

impl UiaWorkerPool {
    const MAX_WORKERS: usize = 2;

    fn dispatch<F>(&mut self, job: UiaJob, spawn_worker: F) -> Result<(), ()>
    where
        F: FnOnce(Arc<UiaWorkerSlot>) -> Result<(), ()>,
    {
        self.workers
            .retain(|slot| slot.state.lock().unwrap_or_else(|e| e.into_inner()).alive);
        for slot in &self.workers {
            let mut st = slot.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.alive && !st.busy {
                st.pending = Some(job);
                slot.cv.notify_one();
                return Ok(());
            }
        }
        if self.workers.len() >= Self::MAX_WORKERS {
            return Err(());
        }
        let slot = Arc::new(UiaWorkerSlot {
            state: Mutex::new(UiaWorkerState {
                pending: Some(job),
                busy: false,
                alive: true,
            }),
            cv: Condvar::new(),
        });
        spawn_worker(Arc::clone(&slot))?;
        self.workers.push(slot);
        Ok(())
    }

    fn retire_if_excess(&mut self, slot: &Arc<UiaWorkerSlot>) -> bool {
        if self.workers.len() <= 1 {
            return false;
        }
        let mut st = slot.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.busy && st.pending.is_none() {
            st.alive = false;
            drop(st);
            self.workers.retain(|w| !Arc::ptr_eq(w, slot));
            return true;
        }
        false
    }
}

static TASKBAR_UIA_WORKERS: OnceLock<Mutex<UiaWorkerPool>> = OnceLock::new();

fn taskbar_uia_workers() -> &'static Mutex<UiaWorkerPool> {
    TASKBAR_UIA_WORKERS.get_or_init(|| Mutex::new(UiaWorkerPool::default()))
}

fn spawn_taskbar_uia_worker(slot: Arc<UiaWorkerSlot>) -> Result<(), ()> {
    std::thread::Builder::new()
        .name("velt-taskbar-uia".to_string())
        .spawn(move || {
            // SAFETY: Initializes COM STA once for this persistent worker thread; balanced by ComGuard::drop.
            let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let _guard = ComGuard(com_hr.is_ok());
            let mut uia: Option<IUIAutomation> = None;

            loop {
                let job = {
                    let mut st = slot.state.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if !st.alive {
                            return;
                        }
                        if let Some(job) = st.pending.take() {
                            st.busy = true;
                            break job;
                        }
                        st = slot.cv.wait(st).unwrap_or_else(|e| e.into_inner());
                    }
                };

                if uia.is_none() {
                    // SAFETY: Creates the standard Windows CUIAutomation COM object once per worker thread.
                    uia = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
                        .ok();
                }
                let tray = HWND(job.tray_raw as *mut c_void);
                let mut notify_copy = job.notify_seed;
                let detected = uia.as_ref().and_then(|instance| {
                    query_taskbar_uia_intervals_with(
                        instance,
                        tray,
                        job.tray_rect,
                        &mut notify_copy,
                    )
                });
                let occupied =
                    occupied_taskbar_intervals(job.tray_rect, detected, job.legacy_task_list);
                {
                    let mut cache = TASKBAR_UIA_CACHE.lock().unwrap_or_else(|e| e.into_inner());
                    if cache.requests.finish(job.id, Instant::now())
                        && cache.tray_hwnd == job.tray_raw
                        && cache.tray_rect == job.tray_rect
                        && cache.notify_seed == job.notify_seed
                        && cache.legacy_task_list == job.legacy_task_list
                    {
                        cache.result = occupied.map(|intervals| (intervals, notify_copy));
                        cache.last_query = Some(Instant::now());
                    }
                }

                let has_pending = {
                    let mut st = slot.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.busy = false;
                    st.pending.is_some()
                };
                if !has_pending {
                    let mut pool = taskbar_uia_workers()
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if pool.retire_if_excess(&slot) {
                        return;
                    }
                }
            }
        })
        .map(|_| ())
        .map_err(|_| ())
}

fn cached_taskbar_uia_intervals(
    tray_hwnd: HWND,
    tray_rect: RECT,
    notify_rc: &mut RECT,
    legacy_task_list: Option<RECT>,
) -> Option<Arc<[Range<i32>]>> {
    let tray_raw = tray_hwnd.0 as isize;
    let notify_seed = *notify_rc;
    let now = Instant::now();
    let (cached, request) = {
        let mut cache = TASKBAR_UIA_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if cache.tray_hwnd != tray_raw
            || cache.tray_rect != tray_rect
            || cache.notify_seed != notify_seed
            || cache.legacy_task_list != legacy_task_list
        {
            cache.requests.invalidate();
            cache.tray_hwnd = tray_raw;
            cache.tray_rect = tray_rect;
            cache.notify_seed = notify_seed;
            cache.legacy_task_list = legacy_task_list;
            cache.last_query = None;
            cache.result = occupied_taskbar_intervals(tray_rect, None, legacy_task_list)
                .map(|occupied| (occupied, notify_seed));
        }
        if cache.requests.expire(now) {
            cache.last_query = Some(now);
            cache.result = occupied_taskbar_intervals(tray_rect, None, legacy_task_list)
                .map(|occupied| (occupied, notify_seed));
        }
        let stale = cache
            .last_query
            .is_none_or(|at| now.saturating_duration_since(at).as_secs() >= 2);
        let request = if stale {
            cache.requests.begin(now)
        } else {
            None
        };
        (cache.result.clone(), request)
    };
    if let Some(id) = request {
        let job = UiaJob {
            id,
            tray_raw,
            tray_rect,
            notify_seed,
            legacy_task_list,
        };
        let dispatched = taskbar_uia_workers()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .dispatch(job, spawn_taskbar_uia_worker);
        if dispatched.is_err() {
            let mut cache = TASKBAR_UIA_CACHE.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            if cache.requests.finish(id, now) {
                cache.last_query = Some(now);
            }
        }
    }
    if let Some((occupied, cached_notify)) = cached {
        *notify_rc = cached_notify;
        return Some(occupied);
    }
    None
}

fn window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 96];
    // SAFETY: hwnd is a live window handle and buf is writable with its full length.
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

fn collect_toolbar_rects(parent: HWND, tray_rect: RECT, depth: u8, out: &mut Vec<RECT>) {
    let mut child = HWND::default();
    loop {
        // SAFETY: enumerating direct children of a live shell window with a null class filter.
        let Ok(next) =
            (unsafe { FindWindowExW(Some(parent), Some(child), PCWSTR::null(), PCWSTR::null()) })
        else {
            break;
        };
        if next.is_invalid() || next == child {
            break;
        }
        child = next;
        // SAFETY: next is a live window handle.
        if !unsafe { IsWindowVisible(next).as_bool() } {
            continue;
        }
        let class = window_class(next);
        if class.eq_ignore_ascii_case("ToolbarWindow32") {
            let mut rc = RECT::default();
            // SAFETY: rc is a writable RECT for a live window handle.
            if unsafe { GetWindowRect(next, &mut rc) }.is_ok()
                && intersect_rect(rc, tray_rect).is_some()
            {
                out.push(rc);
            }
        } else if depth < 2
            && class != "TrayNotifyWnd"
            && (class.eq_ignore_ascii_case("ReBarWindow32")
                || class.eq_ignore_ascii_case("Shell_TrayWnd")
                || class.eq_ignore_ascii_case("Shell_SecondaryTrayWnd")
                || class.eq_ignore_ascii_case("Windows.UI.Composition.DesktopWindowContentBridge"))
        {
            collect_toolbar_rects(next, tray_rect, depth + 1, out);
        }
    }
}

/// Custom taskbar toolbars (e.g. Links/Desktop) live in their own `ToolbarWindow32`
/// bands and are not always exposed through UIA. Their occupied spans must be
/// reserved so the status bar docks beside them instead of vanishing.
fn taskbar_toolbar_intervals(tray: HWND, tray_rect: RECT) -> Vec<Range<i32>> {
    let vertical = tray_rect.bottom - tray_rect.top > tray_rect.right - tray_rect.left;
    let mut rects = Vec::new();
    collect_toolbar_rects(tray, tray_rect, 0, &mut rects);
    let mut intervals: Vec<Range<i32>> = rects
        .into_iter()
        .filter_map(|rc| intersect_rect(rc, tray_rect))
        .map(|rc| taskbar_axis(rc, vertical))
        .filter(|range| range.start < range.end)
        .collect();
    merge_taskbar_intervals(&mut intervals);
    intervals
}

pub fn query_taskbar_geometry_on(monitor: u8) -> Option<TaskbarGeometry> {
    let tray = taskbar_window_for_monitor(monitor)?;
    query_taskbar_geometry_for(tray)
}

pub fn query_taskbar_geometry() -> Option<TaskbarGeometry> {
    // SAFETY: class name is static; FindWindowW returns the primary taskbar handle when present.
    let tray = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok()?;
    query_taskbar_geometry_for(tray)
}

fn query_taskbar_geometry_for(tray: HWND) -> Option<TaskbarGeometry> {
    // SAFETY: class names are static; borrowed shell handles and writable RECT outputs are used only for queries.
    unsafe {
        let mut tray_rc = RECT::default();
        GetWindowRect(tray, &mut tray_rc).ok()?;
        let tray_w = tray_rc.right - tray_rc.left;
        let tray_h = tray_rc.bottom - tray_rc.top;
        if tray_w <= 0 || tray_h <= 0 {
            return None;
        }
        let mut notify_rc = if tray_w >= tray_h {
            RECT {
                left: tray_rc.right - 120,
                top: tray_rc.top,
                right: tray_rc.right,
                bottom: tray_rc.bottom,
            }
        } else {
            RECT {
                left: tray_rc.left,
                top: tray_rc.bottom - 120,
                right: tray_rc.right,
                bottom: tray_rc.bottom,
            }
        };
        if let Ok(notify) = FindWindowExW(Some(tray), None, w!("TrayNotifyWnd"), None) {
            let mut rc = RECT::default();
            if GetWindowRect(notify, &mut rc).is_ok() && rc.right > rc.left {
                notify_rc = rc;
            }
        }
        // Win11 renders its centered XAML taskbar inside DesktopWindowContentBridge while
        // keeping a hidden legacy ReBarWindow32/MSTaskSwWClass child. Treat MSTaskSwWClass
        // as a Win10 task list only when no XAML bridge exists and the child is visible.
        let has_win11_xaml = FindWindowExW(
            Some(tray),
            None,
            w!("Windows.UI.Composition.DesktopWindowContentBridge"),
            None,
        )
        .is_ok();
        let legacy = if has_win11_xaml {
            None
        } else {
            FindWindowExW(Some(tray), None, w!("ReBarWindow32"), None)
                .ok()
                .and_then(|rebar| FindWindowExW(Some(rebar), None, w!("MSTaskSwWClass"), None).ok())
                .filter(|&task| IsWindowVisible(task).as_bool())
        };
        let mut task_rect = RECT::default();
        let fallback =
            legacy.and_then(|task| GetWindowRect(task, &mut task_rect).ok().map(|_| task_rect));
        let mut occupied_vec: Vec<Range<i32>> =
            cached_taskbar_uia_intervals(tray, tray_rc, &mut notify_rc, fallback)
                .map(|a| a.to_vec())
                .unwrap_or_default();
        let toolbar = taskbar_toolbar_intervals(tray, tray_rc);
        occupied_vec.extend(toolbar);
        merge_taskbar_intervals(&mut occupied_vec);
        let occupied_intervals: Arc<[Range<i32>]> = occupied_vec.into();
        Some(TaskbarGeometry {
            tray_rect: tray_rc,
            notify_rect: notify_rc,
            occupied_intervals,
        })
    }
}

fn occupied_taskbar_intervals(
    tray: RECT,
    detected: Option<Vec<Range<i32>>>,
    legacy_task_list: Option<RECT>,
) -> Option<Arc<[Range<i32>]>> {
    let vertical = tray.bottom - tray.top > tray.right - tray.left;
    let mut occupied = detected.filter(|ranges| !ranges.is_empty()).or_else(|| {
        let rect = intersect_rect(legacy_task_list?, tray)?;
        Some(vec![taskbar_axis(rect, vertical)])
    })?;
    if legacy_task_list.is_some() {
        // Start, Search, toolbars and Task View precede the Win10 task list.
        let end = occupied.iter().map(|r| r.end).max()?;
        occupied.clear();
        occupied.push(taskbar_axis(tray, vertical).start..end);
    }
    Some(occupied.into())
}

fn intersect_rect(a: RECT, b: RECT) -> Option<RECT> {
    let r = RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    (r.right > r.left && r.bottom > r.top).then_some(r)
}

/// DPI of the selected taskbar's monitor, independent of the pill's previous monitor.
pub fn query_taskbar_dpi_on(monitor: u8) -> u32 {
    let Some(tray) = taskbar_window_for_monitor(monitor) else {
        return 96;
    };
    // SAFETY: tray is a live taskbar window handle; DPI queries only read system state.
    unsafe {
        let mon = MonitorFromWindow(tray, MONITOR_DEFAULTTONEAREST);
        let mut dpi = GetDpiForWindow(tray).max(96);
        let mut y = dpi;
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi, &mut y);
        dpi.max(96)
    }
}

/// DPI of the primary taskbar's monitor, independent of the pill's previous monitor.
pub fn query_taskbar_dpi() -> u32 {
    // SAFETY: class name is static and stack DPI outputs; shell and monitor handles are borrowed.
    unsafe {
        let Ok(tray) = FindWindowW(w!("Shell_TrayWnd"), None) else {
            return 96;
        };
        let mon = MonitorFromWindow(tray, MONITOR_DEFAULTTONEAREST);
        let mut dpi = GetDpiForWindow(tray).max(96);
        let mut y = dpi;
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi, &mut y);
        dpi.max(96)
    }
}

pub fn compute_taskbar_dock_plan_on(
    monitor: u8,
    full_w: i32,
    full_h: i32,
    split_sizes: Option<((i32, i32), (i32, i32))>,
    preferred_side: TaskbarDockSide,
) -> Option<TaskbarDockLayout> {
    let geom = query_taskbar_geometry_on(monitor)?;
    compute_taskbar_dock_layout(&geom, full_w, full_h, split_sizes, preferred_side)
}

pub fn compute_taskbar_dock_plan(
    full_w: i32,
    full_h: i32,
    split_sizes: Option<((i32, i32), (i32, i32))>,
    preferred_side: TaskbarDockSide,
) -> Option<TaskbarDockLayout> {
    let geom = query_taskbar_geometry()?;
    compute_taskbar_dock_layout(&geom, full_w, full_h, split_sizes, preferred_side)
}

pub fn compute_taskbar_dock_rect(
    pill_w: i32,
    pill_h: i32,
    preferred_side: TaskbarDockSide,
) -> Option<(i32, i32, i32, i32)> {
    match compute_taskbar_dock_plan(pill_w, pill_h, None, preferred_side)? {
        TaskbarDockLayout::Single { rect } => Some(rect),
        TaskbarDockLayout::Split { left, right } => match preferred_side {
            TaskbarDockSide::Left | TaskbarDockSide::Center => Some(left),
            TaskbarDockSide::Right => Some(right),
        },
    }
}

const ZORDER_WALK_LIMIT: usize = 512;
const TASKBAR_TOPMOST_MIN_INTERVAL_MS: u64 = 16;

fn is_window_topmost(hwnd: HWND) -> bool {
    // SAFETY: Read-only extended style query on a valid/candidate HWND.
    let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    (ex & WS_EX_TOPMOST.0 as isize) != 0
}

/// Returns true when `target` appears above `reference` in the Z-order chain.
pub fn is_window_above(target: HWND, reference: HWND) -> bool {
    if target.is_invalid() || reference.is_invalid() || target == reference {
        return false;
    }
    let mut cur = reference;
    for _ in 0..ZORDER_WALK_LIMIT {
        // SAFETY: Traverses the sibling Z-order chain with a strict step limit.
        let Ok(prev) = (unsafe { GetWindow(cur, GW_HWNDPREV) }) else {
            return false;
        };
        if prev.is_invalid() || prev == cur {
            return false;
        }
        if prev == target {
            return true;
        }
        cur = prev;
    }
    false
}

/// Places `taskbar_hwnd` immediately above `tray_hwnd` when it falls behind.
/// Returns `true` when `SetWindowPos` was invoked to restore Z-order.
pub fn ensure_above_taskbar(taskbar_hwnd: HWND, tray_hwnd: HWND) -> bool {
    // SAFETY: Queries visibility/style and repositions only the app-owned taskbar readout window.
    unsafe {
        if taskbar_hwnd.is_invalid() || tray_hwnd.is_invalid() {
            return false;
        }
        if !IsWindowVisible(taskbar_hwnd).as_bool()
            || !IsWindow(Some(tray_hwnd)).as_bool()
            || !IsWindowVisible(tray_hwnd).as_bool()
        {
            return false;
        }
        // If a fullscreen window has pushed the taskbar out of the topmost band,
        // never lift the readout above that fullscreen window.
        if !is_window_topmost(tray_hwnd) {
            return false;
        }
        if is_window_above(taskbar_hwnd, tray_hwnd) {
            return false;
        }
        // When Windows 11 temporarily elevates `tray_hwnd` into an immersive shell
        // Z-order band (e.g. while Start Menu is active), desktop-band Z-order walks
        // cannot see `tray_hwnd` in either direction. Falling back to `HWND_TOPMOST`
        // cannot cross bands and would only cover desktop popups/menus.
        if is_window_topmost(taskbar_hwnd) && !is_window_above(tray_hwnd, taskbar_hwnd) {
            return false;
        }
        let prev = GetWindow(tray_hwnd, GW_HWNDPREV).ok();
        let inserted_relative = match prev {
            Some(above)
                if !above.is_invalid() && above != taskbar_hwnd && is_window_topmost(above) =>
            {
                let _ = SetWindowPos(
                    taskbar_hwnd,
                    Some(above),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
                true
            }
            _ => false,
        };
        if !inserted_relative || !is_window_above(taskbar_hwnd, tray_hwnd) {
            let _ = SetWindowPos(
                taskbar_hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        true
    }
}

thread_local! {
    static TASKBAR_TOPMOST_HWND: Cell<isize> = const { Cell::new(0) };
    static TASKBAR_TOPMOST_TRAY: Cell<isize> = const { Cell::new(0) };
    static TASKBAR_TOPMOST_MONITOR: Cell<u8> = const { Cell::new(0) };
    static TASKBAR_TOPMOST_TRAY_PID: Cell<u32> = const { Cell::new(0) };
    static TASKBAR_TOPMOST_FG_HOOK: Cell<isize> = const { Cell::new(0) };
    static TASKBAR_TOPMOST_CAPTURE_HOOK: Cell<isize> = const { Cell::new(0) };
    static TASKBAR_TOPMOST_REENTRANT: Cell<bool> = const { Cell::new(false) };
    static TASKBAR_TOPMOST_LAST_ADJUST: Cell<Option<Instant>> = const { Cell::new(None) };
}

struct ReentrancyGuard;
impl Drop for ReentrancyGuard {
    fn drop(&mut self) {
        TASKBAR_TOPMOST_REENTRANT.with(|flag| flag.set(false));
    }
}

unsafe extern "system" fn taskbar_topmost_win_event_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _id_event_thread: u32,
    _event_time: u32,
) {
    if TASKBAR_TOPMOST_REENTRANT.with(|flag| flag.replace(true)) {
        return;
    }
    let _guard = ReentrancyGuard;
    let taskbar_raw = TASKBAR_TOPMOST_HWND.with(Cell::get);
    if taskbar_raw == 0 {
        return;
    }
    let taskbar_hwnd = HWND(taskbar_raw as *mut c_void);
    // SAFETY: Visibility/validity queries only inspect live handles on the UI thread.
    unsafe {
        if !IsWindow(Some(taskbar_hwnd)).as_bool() || !IsWindowVisible(taskbar_hwnd).as_bool() {
            return;
        }
    }
    let now = Instant::now();
    if TASKBAR_TOPMOST_LAST_ADJUST
        .with(Cell::get)
        .is_some_and(|at| {
            now.saturating_duration_since(at).as_millis() < TASKBAR_TOPMOST_MIN_INTERVAL_MS as u128
        })
    {
        return;
    }
    let mut tray_raw = TASKBAR_TOPMOST_TRAY.with(Cell::get);
    let mut tray_hwnd = HWND(tray_raw as *mut c_void);
    // SAFETY: Checks whether the cached taskbar window handle is still valid.
    let tray_valid = tray_raw != 0 && unsafe { IsWindow(Some(tray_hwnd)).as_bool() };
    if !tray_valid {
        let monitor = TASKBAR_TOPMOST_MONITOR.with(Cell::get);
        if let Some(resolved) = taskbar_window_for_monitor(monitor) {
            tray_hwnd = resolved;
            tray_raw = resolved.0 as isize;
            TASKBAR_TOPMOST_TRAY.with(|cell| cell.set(tray_raw));
        } else {
            return;
        }
    }
    if ensure_above_taskbar(taskbar_hwnd, tray_hwnd) {
        TASKBAR_TOPMOST_LAST_ADJUST.with(|cell| cell.set(Some(now)));
    }
}

fn unhook_cell(cell: &'static std::thread::LocalKey<Cell<isize>>) {
    let raw = cell.with(|c| c.replace(0));
    if raw != 0 {
        // SAFETY: raw was returned by SetWinEventHook on this UI thread and not yet unhooked.
        unsafe {
            let _ = UnhookWinEvent(HWINEVENTHOOK(raw as *mut c_void));
        }
    }
}

fn window_process_id(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: Read-only thread/process ID query for a valid HWND.
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid
}

/// Keeps the taskbar readout stacked directly above its target taskbar window
/// using out-of-context WinEvent hooks without mutating cross-process ownership.
#[derive(Default)]
pub struct TaskbarTopmostGuard {
    active: bool,
}

impl TaskbarTopmostGuard {
    pub const fn new() -> Self {
        Self { active: false }
    }

    pub fn sync(&mut self, taskbar_hwnd: Option<HWND>, monitor: u8, force_refresh_tray: bool) {
        let Some(taskbar_hwnd) = taskbar_hwnd.filter(|h| !h.is_invalid()) else {
            self.clear();
            return;
        };
        // SAFETY: Validity check on the app-owned taskbar readout handle.
        if !unsafe { IsWindow(Some(taskbar_hwnd)).as_bool() } {
            self.clear();
            return;
        }
        self.active = true;
        TASKBAR_TOPMOST_HWND.with(|c| c.set(taskbar_hwnd.0 as isize));
        let prev_monitor = TASKBAR_TOPMOST_MONITOR.with(|c| c.replace(monitor));
        let cached_tray_raw = TASKBAR_TOPMOST_TRAY.with(Cell::get);
        let tray_valid = cached_tray_raw != 0
            // SAFETY: Validity check on the cached taskbar handle.
            && unsafe { IsWindow(Some(HWND(cached_tray_raw as *mut c_void))).as_bool() };
        let tray_hwnd = if force_refresh_tray || prev_monitor != monitor || !tray_valid {
            let resolved = taskbar_window_for_monitor(monitor);
            TASKBAR_TOPMOST_TRAY.with(|c| c.set(resolved.map_or(0, |h| h.0 as isize)));
            resolved
        } else {
            Some(HWND(cached_tray_raw as *mut c_void))
        };

        if TASKBAR_TOPMOST_FG_HOOK.with(Cell::get) == 0 {
            // SAFETY: Installs an out-of-context UI-thread WinEvent hook skipping our own process.
            let hook = unsafe {
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(taskbar_topmost_win_event_proc),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if !hook.is_invalid() {
                TASKBAR_TOPMOST_FG_HOOK.with(|c| c.set(hook.0 as isize));
            }
        }

        let tray_pid = tray_hwnd.map_or(0, window_process_id);
        let prev_pid = TASKBAR_TOPMOST_TRAY_PID.with(Cell::get);
        if tray_pid == 0 {
            unhook_cell(&TASKBAR_TOPMOST_CAPTURE_HOOK);
            TASKBAR_TOPMOST_TRAY_PID.with(|c| c.set(0));
        } else if tray_pid != prev_pid || TASKBAR_TOPMOST_CAPTURE_HOOK.with(Cell::get) == 0 {
            unhook_cell(&TASKBAR_TOPMOST_CAPTURE_HOOK);
            // SAFETY: Hooks capture start/end only for explorer.exe hosting the target taskbar.
            let hook = unsafe {
                SetWinEventHook(
                    EVENT_SYSTEM_CAPTURESTART,
                    EVENT_SYSTEM_CAPTUREEND,
                    None,
                    Some(taskbar_topmost_win_event_proc),
                    tray_pid,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if !hook.is_invalid() {
                TASKBAR_TOPMOST_CAPTURE_HOOK.with(|c| c.set(hook.0 as isize));
                TASKBAR_TOPMOST_TRAY_PID.with(|c| c.set(tray_pid));
            } else {
                TASKBAR_TOPMOST_TRAY_PID.with(|c| c.set(0));
            }
        }
    }

    pub fn cached_tray_hwnd(&self) -> Option<HWND> {
        if !self.active {
            return None;
        }
        let raw = TASKBAR_TOPMOST_TRAY.with(Cell::get);
        if raw == 0 {
            return None;
        }
        let hwnd = HWND(raw as *mut c_void);
        // SAFETY: Read-only window validity check.
        unsafe { IsWindow(Some(hwnd)).as_bool() }.then_some(hwnd)
    }

    pub fn clear(&mut self) {
        if !self.active
            && TASKBAR_TOPMOST_FG_HOOK.with(Cell::get) == 0
            && TASKBAR_TOPMOST_CAPTURE_HOOK.with(Cell::get) == 0
        {
            return;
        }
        self.active = false;
        unhook_cell(&TASKBAR_TOPMOST_FG_HOOK);
        unhook_cell(&TASKBAR_TOPMOST_CAPTURE_HOOK);
        TASKBAR_TOPMOST_HWND.with(|c| c.set(0));
        TASKBAR_TOPMOST_TRAY.with(|c| c.set(0));
        TASKBAR_TOPMOST_TRAY_PID.with(|c| c.set(0));
        TASKBAR_TOPMOST_LAST_ADJUST.with(|c| c.set(None));
    }
}

impl Drop for TaskbarTopmostGuard {
    fn drop(&mut self) {
        self.clear();
    }
}

/// Moves/resizes the taskbar readout without stealing Z-order above menus/previews,
/// then restores it directly above its target taskbar window if needed.
pub fn sync_taskbar_pill_rect(hwnd: HWND, tray_hwnd: Option<HWND>, x: i32, y: i32, w: i32, h: i32) {
    // SAFETY: hwnd is a valid app-owned pill handle; cur is stack-allocated.
    unsafe {
        let mut cur = RECT::default();
        let changed = GetWindowRect(hwnd, &mut cur).is_err()
            || cur.left != x
            || cur.top != y
            || (cur.right - cur.left) != w
            || (cur.bottom - cur.top) != h;
        if changed {
            let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
    if let Some(tray) = tray_hwnd {
        let _ = ensure_above_taskbar(hwnd, tray);
    }
}

pub fn sync_pill_exact_rect(hwnd: HWND, x: i32, y: i32, w: i32, h: i32, keep_topmost: bool) {
    // SAFETY: hwnd is a valid pill window handle; cur is a stack-allocated RECT.
    unsafe {
        let mut cur = RECT::default();
        let changed = GetWindowRect(hwnd, &mut cur).is_err()
            || cur.left != x
            || cur.top != y
            || (cur.right - cur.left) != w
            || (cur.bottom - cur.top) != h;
        if changed {
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        } else if keep_topmost {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

/// Restores a floating pill within its monitor's work area; never used for taskbar docking.
pub fn sync_floating_pill_position(
    hwnd: HWND,
    pill_w: i32,
    pill_h: i32,
    saved_pos: Option<(i32, i32)>,
) {
    let (x, y) = match saved_pos {
        Some((px, py)) => clamp_pos_to_nearest_monitor(px, py, pill_w, pill_h),
        // Only creation follows the pointer. Refreshing a default-position
        // widget must keep it on its current monitor, even while hidden.
        None => match pill_work_area(hwnd) {
            Some(work) => default_position_in(work, pill_w, pill_h),
            None => return,
        },
    };
    if !pill_is_dragging(hwnd) {
        sync_pill_exact_rect(hwnd, x, y, pill_w, pill_h, false);
    }
}

/// True while this window owns an in-progress drag, before the new position was saved.
pub fn pill_is_dragging(hwnd: HWND) -> bool {
    // SAFETY: Only called for app-owned pill HWNDs on their UI thread. No messages
    // are dispatched between reading the state pointer and reading this cell.
    unsafe {
        let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const PillState;
        state.as_ref().is_some_and(|state| state.dragging.get())
    }
}

pub fn toggle_main_window_visibility(hwnd: HWND) {
    // SAFETY: hwnd is the main window handle on the UI thread.
    unsafe {
        if IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
            super::hide_to_tray(hwnd);
        } else {
            restore_from_tray(hwnd);
        }
    }
}

fn is_window_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    // SAFETY: DWMWA_CLOAKED writes a 4-byte u32 status for a live HWND.
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    hr.is_ok() && cloaked != 0
}

pub fn is_foreground_fullscreen(main_hwnd: HWND, pill_hwnd: HWND) -> bool {
    foreground_fullscreen_monitor(&[main_hwnd, pill_hwnd]).is_some()
}

/// Global fullscreen check across all monitors, excluding app-owned windows.
pub fn is_foreground_fullscreen_any(excluded: &[HWND]) -> bool {
    foreground_fullscreen_monitor(excluded).is_some()
}

/// Only hide a desktop or taskbar widget on the fullscreen app's monitor.
pub fn fullscreen_covers_pill(main_hwnd: HWND, pill_hwnd: HWND) -> bool {
    foreground_fullscreen_monitor(&[main_hwnd, pill_hwnd]).is_some_and(|monitor| {
        // SAFETY: read-only monitor lookup for the live floating window.
        unsafe { MonitorFromWindow(pill_hwnd, MONITOR_DEFAULTTONEAREST) == monitor }
    })
}

fn fullscreen_client(
    origin: POINT,
    client: RECT,
    screen: RECT,
    maximized: bool,
    style: u32,
) -> bool {
    // A maximized custom frame can fill the monitor with an auto-hidden taskbar.
    // A borderless fullscreen popup can retain the previous maximize state.
    let borderless_popup = style & WS_POPUP.0 != 0 && style & (WS_CAPTION.0 | WS_THICKFRAME.0) == 0;
    (!maximized || borderless_popup)
        && origin.x == screen.left
        && origin.y == screen.top
        && client.right == screen.right - screen.left
        && client.bottom == screen.bottom - screen.top
}

fn foreground_fullscreen_monitor(excluded: &[HWND]) -> Option<HMONITOR> {
    // SAFETY: reads the current foreground handle without activating any window.
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_invalid() || excluded.contains(&fg) {
        return None;
    }
    fullscreen_monitor(fg)
}

fn fullscreen_monitor(fg: HWND) -> Option<HMONITOR> {
    // SAFETY: read-only queries; failed lookups during focus changes leave the pill visible.
    unsafe {
        if fg == GetShellWindow()
            || !IsWindowVisible(fg).as_bool()
            || IsIconic(fg).as_bool()
            || is_window_cloaked(fg)
        {
            return None;
        }
        // GetWindowRect includes invisible resize borders. Compare the actual client
        // area in screen coordinates, not the outer frame or the monitor work area.
        let mut client = RECT::default();
        let mut origin = POINT::default();
        if GetClientRect(fg, &mut client).is_err() || !ClientToScreen(fg, &mut origin).as_bool() {
            return None;
        }
        let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(mon, &mut mi).as_bool()
            || !fullscreen_client(
                origin,
                client,
                mi.rcMonitor,
                crate::is_window_maximized(fg),
                GetWindowLongPtrW(fg, GWL_STYLE) as u32,
            )
            || matches!(
                window_class(fg).as_str(),
                "" | "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            )
        {
            return None;
        }
        Some(mon)
    }
}

fn default_position_in(work: RECT, width: i32, height: i32) -> (i32, i32) {
    (
        (work.right - width - 16).max(work.left),
        (work.bottom - height - 16).max(work.top),
    )
}

fn default_pill_pos(width: i32, height: i32) -> (i32, i32) {
    // SAFETY: Queries cursor position and nearest monitor work area with valid stack structs.
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            return default_position_in(mi.rcWork, width, height);
        }
        (32, 32)
    }
}

fn snap_to_monitor_edges(
    hwnd: HWND,
    mut x: i32,
    mut y: i32,
    w: i32,
    h: i32,
    snap_edge: bool,
) -> (i32, i32) {
    // SAFETY: hwnd is a valid window handle and mi.cbSize is initialized for GetMonitorInfoW.
    unsafe {
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return (x, y);
        }
        let work = mi.rcWork;
        let max_x = (work.right - w).max(work.left);
        let max_y = (work.bottom - h).max(work.top);
        x = x.clamp(work.left, max_x);
        y = y.clamp(work.top, max_y);

        if snap_edge {
            if (x - work.left).abs() <= SNAP_THRESHOLD_PX {
                x = work.left + 8;
            } else if (max_x - x).abs() <= SNAP_THRESHOLD_PX {
                x = (max_x - 8).max(work.left);
            }
            if (y - work.top).abs() <= SNAP_THRESHOLD_PX {
                y = work.top + 8;
            } else if (max_y - y).abs() <= SNAP_THRESHOLD_PX {
                y = (max_y - 8).max(work.top);
            }
        }
        (x, y)
    }
}

unsafe extern "system" fn pill_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        // SAFETY: Win32 passes a valid CREATESTRUCTW pointer in lparam during WM_CREATE.
        let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        let state_ptr = cs.lpCreateParams as *mut PillState;
        // SAFETY: The constructor owns an Rc; add the window's reference before publishing its pointer.
        unsafe {
            Rc::increment_strong_count(state_ptr);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        }
        return LRESULT(0);
    }

    // SAFETY: GWLP_USERDATA holds the PillState pointer from WM_CREATE until WM_DESTROY.
    let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut PillState;
    if state_ptr.is_null() {
        // SAFETY: state_ptr is null before WM_CREATE / after WM_DESTROY; forward to DefWindowProcW.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: GWLP_USERDATA owns an Rc; keep a callback reference across reentrant destruction.
    let state = unsafe {
        Rc::increment_strong_count(state_ptr);
        Rc::from_raw(state_ptr)
    };

    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            if wparam.0 != SIZE_MINIMIZED as usize {
                let w = (lparam.0 & 0xFFFF) as u32;
                let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
                if w > 0 && h > 0 {
                    state.pending_size.set(Some((w, h)));
                    state.flush_updates(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: hwnd is a valid window handle in WM_PAINT; BeginPaint/EndPaint are paired.
            unsafe {
                BeginPaint(hwnd, &mut ps);
            }
            if state
                .try_with_handler(|handler| {
                    handler.on_pill_paint(hwnd);
                    handler.take_pill_retry_paint()
                })
                .unwrap_or(true)
            {
                state.deferred_repaint.set(true);
            }
            // SAFETY: ps was initialized by BeginPaint for hwnd above.
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            state.with_handler(hwnd, |_| {});
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let dpi = (wparam.0 & 0xffff) as u32;
            // SAFETY: Win32 passes a valid suggested RECT pointer in lparam for WM_DPICHANGED.
            let suggested = unsafe { &*(lparam.0 as *const RECT) };
            // SAFETY: hwnd is a valid window handle and suggested bounds are finite screen coordinates.
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            // SAFETY: hwnd is a valid window handle on the UI thread.
            let actual_dpi = unsafe { GetDpiForWindow(hwnd) };
            let final_dpi = if actual_dpi > 0 { actual_dpi } else { dpi };
            state.dpi.set(final_dpi);
            state.pending_dpi.set(Some(final_dpi));
            state.flush_updates(hwnd);
            super::invalidate(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if state.input_blocked() {
                return LRESULT(0);
            }
            let scale = state.dpi.get().max(96) as f32 / 96.0;
            let lx = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            if state
                .try_with_handler(|handler| handler.on_pill_quick_action(lx, ly))
                .unwrap_or(false)
            {
                return LRESULT(0);
            }
            let locked = state
                .handler
                .try_borrow()
                .is_ok_and(|handler| handler.is_pill_locked());
            if !locked {
                let mut cursor = POINT::default();
                let mut rect = RECT::default();
                // SAFETY: hwnd is valid and cursor/rect are stack-allocated Win32 structs.
                unsafe {
                    let _ = GetCursorPos(&mut cursor);
                    let _ = GetWindowRect(hwnd, &mut rect);
                    SetCapture(hwnd);
                }
                state.dragging.set(true);
                state.moved_during_drag.set(false);
                state.drag_start_cursor.set(cursor);
                state.drag_start_win.set(POINT {
                    x: rect.left,
                    y: rect.top,
                });
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if state.input_blocked() {
                state.cancel_drag();
                return LRESULT(0);
            }
            if !state.tracking_leave.get() {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: hwnd is valid and tme.cbSize matches TRACKMOUSEEVENT.
                unsafe {
                    if TrackMouseEvent(&mut tme).is_ok() {
                        state.tracking_leave.set(true);
                    }
                }
            }
            let scale = state.dpi.get().max(96) as f32 / 96.0;
            let lx = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            state.with_handler(hwnd, |handler| handler.on_pill_hover(hwnd, lx, ly));

            if state.dragging.get() {
                let mut cursor = POINT::default();
                // SAFETY: hwnd is valid and cursor is a stack-allocated POINT.
                unsafe {
                    let _ = GetCursorPos(&mut cursor);
                    let start_cursor = state.drag_start_cursor.get();
                    let start_win = state.drag_start_win.get();
                    let dx = cursor.x - start_cursor.x;
                    let dy = cursor.y - start_cursor.y;
                    if dx.abs() > 2 || dy.abs() > 2 {
                        state.moved_during_drag.set(true);
                    }
                    let nx = start_win.x + dx;
                    let ny = start_win.y + dy;
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            state.tracking_leave.set(false);
            state.with_handler(hwnd, |handler| handler.on_pill_mouse_leave(hwnd));
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let drag = state.cancel_drag();
            if drag && !state.input_blocked() && state.moved_during_drag.get() {
                let mut rect = RECT::default();
                // SAFETY: hwnd is valid and rect is a stack-allocated RECT.
                if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok() {
                    let w = rect.right - rect.left;
                    let h = rect.bottom - rect.top;
                    let snap_edge = state
                        .handler
                        .try_borrow()
                        .map_or(true, |handler| handler.pill_snap_edge());
                    let (sx, sy) =
                        snap_to_monitor_edges(hwnd, rect.left, rect.top, w, h, snap_edge);
                    // SAFETY: hwnd is a valid window handle on the UI thread.
                    unsafe {
                        let _ = SetWindowPos(
                            hwnd,
                            None,
                            sx,
                            sy,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                    state.with_handler(hwnd, |handler| handler.on_pill_moved(sx, sy));
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            state.cancel_drag();
            if !state.input_blocked() {
                state.with_handler(hwnd, |handler| handler.on_pill_double_click());
            }
            LRESULT(0)
        }
        WM_CANCELMODE => {
            state.cancel_drag();
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            state.dragging.set(false);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            if !state.input_blocked() {
                state.with_handler(hwnd, |handler| handler.on_pill_right_click(hwnd));
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            state.with_handler(hwnd, |handler| handler.on_pill_workarea_changed(hwnd));
            LRESULT(0)
        }
        WM_DESTROY => {
            state.destroyed.set(true);
            // SAFETY: Detach and release only the window's Rc; active callbacks and construction retain theirs.
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Rc::from_raw(state_ptr));
            }
            LRESULT(0)
        }
        // SAFETY: Standard Win32 default window procedure for unhandled messages.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
#[path = "pill_tests.rs"]
mod tests;
