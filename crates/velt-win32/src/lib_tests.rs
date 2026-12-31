//! Win32 binding helper unit tests.
//!
//! Extracted from the parent module to keep production files focused.

use super::*;

#[test]
fn isolated_window_dispatch_keeps_nested_events_and_limits_busy_work() {
    #[derive(Default)]
    struct Fake {
        sequence: Vec<i32>,
        overflow: usize,
        init: usize,
        shown: usize,
        hidden: usize,
        icons: usize,
    }
    impl WindowHandler for Fake {
        fn on_create(&mut self, _: HWND, _: u32) {}
        fn on_paint(&mut self, _: HWND) {}
        fn on_resize(&mut self, _: HWND, _: u32, _: u32) {}
        fn on_dpi_changed(&mut self, _: HWND, _: u32) {}
        fn on_mouse_move(&mut self, _: HWND, _: f32, _: f32) {}
        fn on_mouse_down(&mut self, _: HWND, _: f32, _: f32) {}
        fn on_mouse_up(&mut self, _: HWND, _: f32, _: f32) {}
        fn on_mouse_right_up(&mut self, _: HWND, _: f32, _: f32) {}
        fn on_mouse_double_click(&mut self, _: HWND, _: f32, _: f32) {}
        fn on_mouse_wheel(&mut self, _: HWND, _: f32, _: f32, _: f32) {}
        fn on_key_down(&mut self, _: HWND, _: u16, _: bool) {}
        fn on_char(&mut self, _: HWND, _: char) {}
        fn on_timer(&mut self, _: HWND) {}
        fn on_files_dropped(&mut self, _: HWND, _: Vec<String>) {}
        fn on_snapshot_ready(&mut self, _: HWND) {}
        fn on_hidden_to_tray(&mut self) {
            self.hidden += 1;
        }
        fn on_shown_from_tray(&mut self, _: HWND) {
            self.shown += 1;
        }
        fn is_drag_region(&self, _: f32, _: f32) -> bool {
            false
        }
        fn ime_position(&self) -> Option<(f32, f32)> {
            None
        }
        fn on_global_hotkey(&mut self, _: HWND, id: i32, _: HotkeyConfig) {
            self.sequence.push(id);
        }
        fn on_hotkey_overflow(&mut self, _: HWND) {
            self.overflow += 1;
        }
        fn on_deferred_init(&mut self, _: HWND) {
            self.init += 1;
        }
        fn on_icon_ready(&mut self, _: HWND) {
            self.icons += 1;
        }
    }
    let state = WindowState::new(Fake::default(), &WindowConfig::default());
    let hwnd = HWND::default();
    let key = HotkeyConfig::new(3, 0x4d).unwrap();
    let ids = [
        TOGGLE_WINDOW_HOTKEY_ID,
        TOGGLE_PILL_HOTKEY_ID,
        TOGGLE_PILL_HOTKEY_ID,
    ];
    state.with_handler(hwnd, |handler| {
        for id in ids {
            state.queue_hotkey(id, key);
        }
        state.deferred_hidden.set(Some(false));
        state.deferred_init.set(true);
        state.deferred_init.set(true);
        state.queue_icons(hwnd, || panic!("nested dispatch must defer"));
        state.flush_deferred(hwnd);
        assert!(handler.sequence.is_empty());
    });
    state.deferred_hidden.set(Some(false));
    state.flush_deferred(hwnd);
    assert_eq!(state.handler.borrow().sequence, ids);
    assert_eq!(state.handler.borrow().shown, 1);
    assert_eq!(state.handler.borrow().init, 1);
    state.deferred_hidden.set(Some(true));
    state.flush_deferred(hwnd);
    assert_eq!(state.handler.borrow().hidden, 1);
    state.queue_icons(hwnd, || false);
    assert!(!state.icon_pending.get());
    assert_eq!(state.handler.borrow().icons, 2);
    for _ in 0..35 {
        state.queue_hotkey(TOGGLE_WINDOW_HOTKEY_ID, key);
    }
    state.flush_deferred(hwnd);
    assert_eq!(state.handler.borrow().overflow, 1);
    assert_eq!(state.handler.borrow().sequence.len(), 35);
    assert_eq!(dispatch_message_status(1), Ok(true));
    assert_eq!(dispatch_message_status(-1), Err(()));
    assert_eq!(dispatch_message_status(0), Ok(false));
}

#[test]
fn isolated_window_activation_requires_ack_and_dpi_is_applied_once() {
    let mut attempts = 0;
    assert!(activate_with_retry(
        || {
            attempts += 1;
            attempts == 3
        },
        || {}
    ));
    assert_eq!(attempts, 3);
    let mut delay = 0;
    assert!(!activate_with_retry(|| false, || delay += 1));
    assert_eq!(delay, 7);
    let monitor = RECT {
        left: 0,
        top: 0,
        right: 4000,
        bottom: 3000,
    };
    let work = RECT { top: 42, ..monitor };
    assert_eq!(placement_origin(monitor, work, monitor), (0, 42));
    for dpi in [96, 120, 144, 192] {
        let c = WindowConfig {
            x: Some(-2000),
            y: Some(-1000),
            width: 1100,
            height: 700,
            min_width: 320,
            min_height: 240,
            source_dpi: Some(dpi),
            ..Default::default()
        };
        assert_eq!(initial_bounds(&c, dpi, Some(work)), (0, 42, 1100, 700));
        let (_, _, w, h) = initial_bounds(&c, 96, Some(work));
        assert_eq!(w, ((1100 * 96 + dpi / 2) / dpi) as i32);
        assert_eq!(h, ((700 * 96 + dpi / 2) / dpi) as i32);
    }
    let small = RECT {
        left: -800,
        top: 24,
        right: 0,
        bottom: 480,
    };
    assert_eq!(
        initial_bounds(&WindowConfig::default(), 192, Some(small)),
        (-800, 24, 800, 456)
    );
}

#[test]
fn isolated_window_file_picker_checks_full_paths_and_cancel() {
    let path = format!("{}😀.txt", "A".repeat(4096));
    let wide: Vec<u16> = path.encode_utf16().collect();
    let got = dropped_paths(2, |_, buf| {
        if let Some(buf) = buf {
            assert_eq!(buf.len(), wide.len() + 1);
            buf[..wide.len()].copy_from_slice(&wide);
            buf[wide.len()] = 0;
        }
        wide.len() as u32
    });
    assert_eq!(got, Some(vec![path.clone(), path]));
    assert!(dropped_paths(1, |_, buf| if buf.is_none() { 1024 } else { 1023 }).is_none());
    assert!(dropped_paths(1, |_, _| 32768).is_none());
    assert!(decode_dialog_path(&[0xd83d, 0]).is_none());
    assert!(dialog_failure(0).is_none());
    assert!(dialog_failure(0x3003).unwrap().contains("超限"));
    assert!(dialog_failure(0x1234).unwrap().contains("1234"));
}

#[test]
fn isolated_clipboard_preparation_and_limits_are_loss_aware() {
    use std::cell::Cell;
    struct Fake<'a>(&'a Cell<u32>);
    impl Drop for Fake<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1)
        }
    }
    let drops = Cell::new(0);
    assert!(!publish_prepared::<Fake>(None, |_| panic!(
        "no open or clear on allocation failure"
    )));
    assert!(!publish_prepared(Some(Fake(&drops)), |_| false));
    assert_eq!(drops.get(), 1);
    assert!(publish_prepared(Some(Fake(&drops)), |_| true));
    assert_eq!(drops.get(), 1);
    let mut text = vec![65u16; 32767];
    text.extend([0xd83d, 0xde00]);
    assert_eq!(decode_clipboard(&text), ClipboardRead::TooLong);
    text[32768] = 0;
    assert_eq!(decode_clipboard(&text), ClipboardRead::Invalid);
    text[32767] = 66;
    assert!(matches!(decode_clipboard(&text),ClipboardRead::Text(t) if t.len()==32768));
}

#[test]
fn isolated_tray_restart_retries_and_falls_back_without_shell_calls() {
    assert_eq!(
        tray_step(TrayEvent::Initial, 0, true, || panic!()),
        TrayStep::Registered
    );
    assert_eq!(
        tray_step(TrayEvent::ShellRestart, 120, false, || true),
        TrayStep::Retry(0)
    );
    assert_eq!(
        tray_step(TrayEvent::Retry, 0, false, || panic!()),
        TrayStep::Retry(1)
    );
    assert_eq!(
        tray_step(TrayEvent::Retry, 1, true, || panic!()),
        TrayStep::Registered
    );
    assert_eq!(
        tray_step(TrayEvent::ShellRestart, 0, false, || false),
        TrayStep::VisibleFallback
    );
    assert_eq!(
        tray_step(TrayEvent::Initial, 0, false, || false),
        TrayStep::VisibleFallback
    );
    assert_eq!(
        tray_step(TrayEvent::Retry, 119, false, || panic!()),
        TrayStep::VisibleFallback
    );
}

#[test]
fn isolated_tray_duplicate_add_falls_back_to_modify() {
    assert!(tray_add_result(true, || panic!()));
    assert!(tray_add_result(false, || true));
    assert!(!tray_add_result(false, || false));
}

#[test]
fn isolated_start_minimized_never_shows_before_tray_fallback() {
    let minimized = WindowConfig {
        start_minimized: true,
        ..Default::default()
    };
    assert!(startup_show_command(&minimized).is_none());
    let minimized_maximized = WindowConfig {
        start_minimized: true,
        maximized: true,
        ..Default::default()
    };
    assert!(startup_show_command(&minimized_maximized).is_none());

    let normal = WindowConfig::default();
    assert_eq!(
        startup_show_command(&normal).map(|command| command.0),
        Some(SW_SHOW.0)
    );
    let maximized = WindowConfig {
        maximized: true,
        ..Default::default()
    };
    assert_eq!(
        startup_show_command(&maximized).map(|command| command.0),
        Some(SW_SHOWMAXIMIZED.0)
    );

    assert!(tray_visible_fallback_shows(
        TrayStep::VisibleFallback,
        false
    ));
    assert!(!tray_visible_fallback_shows(
        TrayStep::VisibleFallback,
        true
    ));
    assert!(!tray_visible_fallback_shows(TrayStep::Retry(0), false));
}

#[test]
fn immersive_color_set_lparam_matches_exact_utf16_only() {
    let mut exact: Vec<u16> = "ImmersiveColorSet".encode_utf16().collect();
    exact.push(0);
    assert!(is_immersive_color_set_lparam(LPARAM(
        exact.as_ptr() as isize
    )));
    let mut prefix: Vec<u16> = "ImmersiveColorSetExtra".encode_utf16().collect();
    prefix.push(0);
    assert!(!is_immersive_color_set_lparam(LPARAM(
        prefix.as_ptr() as isize
    )));
    let mut other: Vec<u16> = "Environment".encode_utf16().collect();
    other.push(0);
    assert!(!is_immersive_color_set_lparam(LPARAM(
        other.as_ptr() as isize
    )));
    assert!(!is_immersive_color_set_lparam(LPARAM(0)));
}

#[test]
fn explorer_restart_clears_tray_render_cache() -> windows_core::Result<()> {
    // SAFETY: STATIC is built in; this test owns the hidden window and its notification icon.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("Velt tray test"),
            WS_POPUP,
            0,
            0,
            100,
            100,
            None,
            None,
            None,
            None,
        )?
    };
    let key = (
        0,
        TrayIconStyle::AppIcon,
        16,
        20,
        40,
        3,
        6,
        false,
        [0; TRAY_SPARK_SAMPLES],
        0,
    );
    LAST_TRAY_ICON.with(|last| last.set(Some(key)));
    assert!(taskbar_created_message() >= 0xC000);
    assert_eq!(taskbar_created_message(), taskbar_created_message());
    recover_tray_icon(hwnd);
    assert_eq!(LAST_TRAY_ICON.with(Cell::get), None);
    remove_tray_icon(hwnd);
    // SAFETY: the notification icon no longer refers to the owned test window.
    unsafe {
        DestroyWindow(hwnd)?;
    }
    Ok(())
}

#[test]
fn window_class_reuse_rejects_a_different_procedure() -> windows_core::Result<()> {
    unsafe extern "system" fn first(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        // SAFETY: Forwards the original Win32 callback arguments.
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }
    unsafe extern "system" fn second(_: HWND, _: u32, _: WPARAM, _: LPARAM) -> LRESULT {
        LRESULT(0)
    }
    // SAFETY: Static names and procedure addresses remain live; no window is created.
    unsafe {
        let mut class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            hInstance: GetModuleHandleW(None)?.into(),
            lpszClassName: w!("VeltClassIdentityTest"),
            lpfnWndProc: Some(first),
            ..Default::default()
        };
        register_window_class(&class)?;
        register_window_class(&class)?;
        class.lpfnWndProc = Some(second);
        assert!(register_window_class(&class).is_err());
        windows::Win32::UI::WindowsAndMessaging::UnregisterClassW(
            class.lpszClassName,
            Some(class.hInstance),
        )?;
    }
    Ok(())
}

use windows::Win32::UI::WindowsAndMessaging::GWLP_WNDPROC;

#[test]
fn reentrant_updates_and_forced_close_defer_until_menu_handler_returns() -> windows_core::Result<()>
{
    struct ReentrantHandler {
        hotkeys: usize,
        viewport: (u32, u32),
        viewport_dpi: u32,
        tray_recreated: usize,
        snapshots: usize,
        timers: usize,
        active_borrows: usize,
        max_concurrent_borrows: usize,
    }
    impl WindowHandler for ReentrantHandler {
        fn on_tray_recreated(&mut self, _: HWND) {
            assert_eq!(LAST_TRAY_ICON.with(Cell::get), None);
            self.tray_recreated += 1;
        }
        fn on_memory_clean_hotkey(&mut self, hwnd: HWND, hotkey: HotkeyConfig) {
            // SAFETY: The test window remains live during dispatch.
            assert!(!unsafe { IsWindowVisible(hwnd).as_bool() });
            assert_eq!(hotkey, HotkeyConfig::new(3, 0x4D).unwrap());
            self.hotkeys += 1;
        }
        fn on_create(&mut self, _hwnd: HWND, _dpi: u32) {}
        fn on_resize(&mut self, _hwnd: HWND, width: u32, height: u32) {
            self.viewport = (width, height);
        }
        fn on_dpi_changed(&mut self, _hwnd: HWND, dpi: u32) {
            self.viewport_dpi = dpi;
        }
        fn on_paint(&mut self, _hwnd: HWND) {}
        fn is_drag_region(&self, _x: f32, _y: f32) -> bool {
            false
        }
        fn on_mouse_move(&mut self, _hwnd: HWND, _x: f32, _y: f32) {}
        fn on_mouse_down(&mut self, _hwnd: HWND, _x: f32, _y: f32) {}
        fn on_mouse_up(&mut self, _hwnd: HWND, _x: f32, _y: f32) {}
        fn on_mouse_right_up(&mut self, hwnd: HWND, _x: f32, _y: f32) {
            struct ClosingMenu(HWND);
            impl PopupMenuHandler for ClosingMenu {
                fn on_menu_paint(&mut self, _: HWND, _: Option<(f32, f32)>, _: bool) {}
                fn on_menu_size(&mut self, _: HWND, _: u32, _: u32) {
                    force_close_window(self.0);
                }
                fn on_menu_dpi_changed(&mut self, _: HWND, _: u32) {}
                fn hit_test_command(&self, _: f32, _: f32) -> Option<usize> {
                    None
                }
            }
            assert_eq!(
                show_popup_menu(hwnd, 100.0, 100.0, false, ClosingMenu(hwnd)),
                None
            );
            // SAFETY: Destruction must be deferred until this borrowed handler returns.
            assert_ne!(unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) }, 0);
            self.snapshots += 1;
        }
        fn on_mouse_double_click(&mut self, _hwnd: HWND, _x: f32, _y: f32) {}
        fn on_mouse_wheel(&mut self, _hwnd: HWND, _x: f32, _y: f32, _delta: f32) {}
        fn on_key_down(&mut self, _hwnd: HWND, _vk: u16, _ctrl: bool) {}
        fn on_char(&mut self, _hwnd: HWND, _ch: char) {}
        fn on_files_dropped(&mut self, _hwnd: HWND, _paths: Vec<String>) {}
        fn on_hidden_to_tray(&mut self) {}
        fn ime_position(&self) -> Option<(f32, f32)> {
            None
        }
        fn on_snapshot_ready(&mut self, _hwnd: HWND) {
            self.active_borrows += 1;
            self.max_concurrent_borrows = self.max_concurrent_borrows.max(self.active_borrows);
            self.snapshots += 1;
            self.active_borrows -= 1;
        }
        fn on_timer(&mut self, _hwnd: HWND) {
            self.active_borrows += 1;
            self.max_concurrent_borrows = self.max_concurrent_borrows.max(self.active_borrows);
            self.timers += 1;
            self.active_borrows -= 1;
        }
        fn on_tray_right_click(&mut self, hwnd: HWND) {
            self.active_borrows += 1;
            self.max_concurrent_borrows = self.max_concurrent_borrows.max(self.active_borrows);
            ANIM_PERIOD_ACTIVE.store(true, Ordering::Relaxed);
            // Simulate nested modal message loop dispatching WM_APP_SNAPSHOT and WM_TIMER back to hwnd.
            remove_tray_icon(hwnd);
            // SAFETY: hwnd is a valid test window with WindowState attached in GWLP_USERDATA.
            unsafe {
                SendMessageW(hwnd, taskbar_created_message(), None, None);
                SendMessageW(
                    hwnd,
                    WM_HOTKEY,
                    Some(WPARAM(MEMORY_CLEAN_HOTKEY_ID as usize)),
                    Some(LPARAM((0x4D << 16) | 3)),
                );
                assert_eq!(self.hotkeys, 0);
                let _ = SendMessageW(hwnd, WM_APP_SNAPSHOT, Some(WPARAM(0)), Some(LPARAM(0)));
                let _ = SendMessageW(hwnd, WM_TIMER, Some(WPARAM(ANIM_TIMER_ID)), Some(LPARAM(0)));
            }
            assert_eq!(self.snapshots, 0);
            assert_eq!(self.timers, 0);
            assert_eq!(self.tray_recreated, 2);
            self.active_borrows -= 1;
        }
    }

    // SAFETY: STATIC is a built-in window class; this test owns the hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("Velt reentrancy test"),
            WS_POPUP,
            0,
            0,
            100,
            100,
            None,
            None,
            None,
            None,
        )?
    };
    let state = Box::new(WindowState {
        deferred_size: Cell::new(None),
        deferred_hotkey: RefCell::default(),
        hotkey_overflow: Cell::new(false),
        deferred_init: Cell::new(false),
        handler: RefCell::new(ReentrantHandler {
            hotkeys: 0,
            viewport: (0, 0),
            viewport_dpi: 0,
            tray_recreated: 0,
            snapshots: 0,
            timers: 0,
            active_borrows: 0,
            max_concurrent_borrows: 0,
        }),
        min_width: 100,
        min_height: 100,
        dpi: Cell::new(96),
        tray_added: Cell::new(false),
        tray_retry_attempts: Cell::new(0),
        resources_released: Cell::new(false),
        deferred_tray_recreated: Cell::new(false),
        pending_surrogate: Cell::new(None),
        icon_pending: Cell::new(false),
        tracking_mouse_leave: Cell::new(false),
        size: Cell::new((0, 0, 0)),
        deferred_snapshot: Cell::new(false),
        deferred_icon_ready: Cell::new(false),
        deferred_anim_timer: Cell::new(false),
        deferred_caret_timer: Cell::new(false),
        deferred_repaint: Cell::new(false),
        deferred_activate: Cell::new(false),
        deferred_update_check: Cell::new(false),
        deferred_hidden: Cell::new(None),
        deferred_close: Cell::new(false),
    });
    let state_ptr = Box::into_raw(state);
    // SAFETY: Test owns the state until nested dispatch and deferred destruction both finish.
    unsafe {
        SetWindowLongPtrW(
            hwnd,
            GWLP_WNDPROC,
            wnd_proc::<ReentrantHandler> as *const () as isize,
        );
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        let st = &*state_ptr;
        // WM_SIZE can arrive while a click or a modal handler still owns the app.
        for (width, height) in [(1920, 1080), (1240, 780), (2560, 1440), (1240, 780)] {
            st.with_handler(hwnd, |handler| {
                let previous = handler.viewport;
                SendMessageW(
                    hwnd,
                    WM_SIZE,
                    Some(WPARAM(0)),
                    Some(LPARAM((height << 16) | width)),
                );
                assert_eq!(handler.viewport, previous);
                assert!(st.deferred_size.get().is_some());
            });
            assert_eq!(st.handler.borrow().viewport, (width as u32, height as u32));
            assert_eq!(st.handler.borrow().viewport_dpi, st.dpi.get());
            assert!(st.deferred_size.get().is_none());
        }
        st.with_handler(hwnd, |_| toggle_maximize_window(hwnd));
        let mut command = MSG::default();
        assert!(
            windows::Win32::UI::WindowsAndMessaging::PeekMessageW(
                &mut command,
                Some(hwnd),
                WM_SYSCOMMAND,
                WM_SYSCOMMAND,
                windows::Win32::UI::WindowsAndMessaging::PM_REMOVE,
            )
            .as_bool()
        );
        assert_eq!(command.wParam.0, SC_MAXIMIZE as usize);
        for _ in 0..2 {
            remove_tray_icon(hwnd);
            LAST_TRAY_ICON.with(|last| {
                last.set(Some((
                    hwnd.0 as isize,
                    TrayIconStyle::AppIcon,
                    16,
                    0,
                    0,
                    0,
                    0,
                    false,
                    [0; TRAY_SPARK_SAMPLES],
                    0,
                )))
            });
            SendMessageW(hwnd, taskbar_created_message(), None, None);
        }
        assert_eq!(st.handler.borrow().tray_recreated, 2);
        let _ = SendMessageW(
            hwnd,
            WM_APP_TRAY,
            Some(WPARAM(0)),
            Some(LPARAM(WM_RBUTTONUP as isize)),
        );
        ANIM_PERIOD_ACTIVE.store(false, Ordering::Relaxed);
        let st = &*state_ptr;
        let h = st.handler.borrow();
        assert_eq!(h.tray_recreated, 3);
        assert_eq!(h.max_concurrent_borrows, 1, "handler was never called");
        assert_eq!(h.snapshots, 1);
        assert_eq!(h.timers, 1);
        assert_eq!(h.hotkeys, 1);
        drop(h);
        let _ = SendMessageW(hwnd, WM_RBUTTONUP, Some(WPARAM(0)), Some(LPARAM(0)));
        assert_eq!(st.handler.borrow().snapshots, 2);
        assert_ne!(GetWindowLongPtrW(hwnd, GWLP_USERDATA), 0);
        let mut message = MSG::default();
        use windows::Win32::UI::WindowsAndMessaging::{IsWindow, PM_REMOVE, PeekMessageW, WM_QUIT};
        assert!(PeekMessageW(&mut message, Some(hwnd), WM_CLOSE, WM_CLOSE, PM_REMOVE).as_bool());
        DispatchMessageW(&message);
        assert!(!IsWindow(Some(hwnd)).as_bool());
        while PeekMessageW(&mut message, None, WM_CLOSE, WM_CLOSE, PM_REMOVE).as_bool() {}
        let _ = PeekMessageW(&mut message, None, WM_QUIT, WM_QUIT, PM_REMOVE);
        drop(Box::from_raw(state_ptr));
    }
    Ok(())
}

#[test]
fn center_in_work_area_primary_monitor() {
    let work = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1032,
    };
    assert_eq!(center_in_work_area(work, 1240, 780), (340, 126));
}

#[test]
fn center_in_work_area_secondary_monitors() {
    let left_monitor = RECT {
        left: -1920,
        top: 0,
        right: 0,
        bottom: 1040,
    };
    assert_eq!(center_in_work_area(left_monitor, 1240, 780), (-1580, 130));

    let right_monitor = RECT {
        left: 1920,
        top: 120,
        right: 3840,
        bottom: 1160,
    };
    assert_eq!(center_in_work_area(right_monitor, 1240, 780), (2260, 250));
}

#[test]
fn center_in_work_area_clamps_when_window_exceeds_work_area() {
    let small_work = RECT {
        left: 100,
        top: 48,
        right: 900,
        bottom: 648,
    };
    assert_eq!(center_in_work_area(small_work, 1240, 780), (100, 48));
}

#[test]
fn maximized_minmax_respects_work_area_on_primary_and_secondary_monitors() {
    let primary_mon = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    let primary_work = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1032,
    };
    let (pos, size) = compute_maximized_minmax(primary_mon, primary_work);
    assert_eq!((pos.x, pos.y), (0, 0));
    assert_eq!((size.x, size.y), (1920, 1032));

    let left_top_taskbar_mon = RECT {
        left: -2560,
        top: 0,
        right: 0,
        bottom: 1440,
    };
    let left_top_taskbar_work = RECT {
        left: -2560,
        top: 48,
        right: -60,
        bottom: 1440,
    };
    let (pos2, size2) = compute_maximized_minmax(left_top_taskbar_mon, left_top_taskbar_work);
    assert_eq!((pos2.x, pos2.y), (0, 48));
    assert_eq!((size2.x, size2.y), (2500, 1392));
}

#[test]
fn clamp_maximized_client_rect_trims_invisible_resize_frame() {
    let work = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1032,
    };
    let proposed_with_frame = RECT {
        left: -8,
        top: -8,
        right: 1928,
        bottom: 1040,
    };
    let clamped = clamp_maximized_client_rect(proposed_with_frame, work);
    assert_eq!(clamped.left, 0);
    assert_eq!(clamped.top, 0);
    assert_eq!(clamped.right, 1920);
    assert_eq!(clamped.bottom, 1032);
}

#[test]
fn dpi_coordinate_conversions_round_trip_across_scales() {
    for dpi in [96u32, 120, 144, 192] {
        let dip = physical_to_dip(1500, dpi);
        let phys = dip_to_physical(dip, dpi);
        assert_eq!(phys, 1500);
    }
    assert!((physical_to_dip(144, 144) - 96.0).abs() < 0.01);
    assert!((physical_to_dip(192, 192) - 96.0).abs() < 0.01);
    assert!((physical_to_dip(120, 120) - 96.0).abs() < 0.01);
}

#[test]
fn tray_spark_cache_uses_exact_twelve_sample_pixel_heights() {
    for size in [16, 32] {
        let mut history = [30.0; 24];
        let key = tray_spark_heights(size, 30.0, &history);
        let pixels = render_tray_icon_pixels(size, TrayIconStyle::Sparkline, 30.0, 0.0, &history);
        history[..12].fill(100.0);
        assert_eq!(key, tray_spark_heights(size, 30.0, &history));
        assert_eq!(
            pixels,
            render_tray_icon_pixels(size, TrayIconStyle::Sparkline, 30.0, 0.0, &history)
        );
        history[12] = 75.0;
        assert_ne!(key, tray_spark_heights(size, 30.0, &history));
        assert_ne!(
            pixels,
            render_tray_icon_pixels(size, TrayIconStyle::Sparkline, 30.0, 0.0, &history)
        );
        assert_eq!(
            tray_spark_heights(size, 50.0, &[]),
            tray_spark_heights(size, 0.0, &[50.0])
        );
        for value in [0.0, 5.0, 17.0, 51.0, 100.0] {
            let heights = tray_spark_heights(size, 30.0, &[value]);
            let image =
                render_tray_icon_pixels(size, TrayIconStyle::Sparkline, 30.0, 0.0, &[value]);
            let scale = size / 16;
            for (column, height) in heights.into_iter().enumerate() {
                let x = 2 * scale + column * scale;
                let filled = (2 * scale..size - 2 * scale)
                    .filter(|&y| {
                        matches!(
                            image[y * size + x],
                            TRAY_COBALT_COLOR | TRAY_COBALT_SOFT_COLOR
                        )
                    })
                    .count();
                assert_eq!(filled, usize::from(height));
            }
        }
    }
}

#[test]
fn tray_bar_cache_matches_sixteen_and_thirty_two_pixel_rows() {
    assert_eq!(tray_bar_rows(16, 11.0), tray_bar_rows(16, 14.0));
    assert_ne!(tray_bar_rows(32, 11.0), tray_bar_rows(32, 14.0));
    for size in [16, 32] {
        for value in [0.0, 11.0, 14.0, 25.0, 62.5, 100.0] {
            let image = render_tray_icon_pixels(size, TrayIconStyle::Bar, value, value, &[]);
            let scale = size / 16;
            for (x, color) in [
                (
                    3 * scale,
                    if value >= 80.0 {
                        TRAY_AMBER_COLOR
                    } else {
                        TRAY_COBALT_COLOR
                    },
                ),
                (9 * scale, 0xFF18_181B),
            ] {
                let rows = (3 * scale..size - 3 * scale)
                    .filter(|&y| image[y * size + x] == color)
                    .count();
                assert_eq!(rows as u32, tray_bar_rows(size, value));
            }
        }
    }
}

#[test]
fn tray_icon_pixels_render_all_styles_and_amber_high_load() {
    let spark = [12.0, 25.0, 40.0, 62.0, 84.0];
    let p16 = render_tray_icon_pixels(16, TrayIconStyle::Sparkline, 84.0, 50.0, &spark);
    assert_eq!(p16.len(), 16 * 16);
    assert!(p16.contains(&TRAY_AMBER_COLOR));

    let p32 = render_tray_icon_pixels(32, TrayIconStyle::Sparkline, 35.0, 50.0, &[20.0, 35.0]);
    assert_eq!(p32.len(), 32 * 32);
    assert!(p32.contains(&TRAY_COBALT_COLOR));
    assert!(!p32.contains(&TRAY_AMBER_COLOR));

    let bar_hi = render_tray_icon_pixels(16, TrayIconStyle::Bar, 80.0, 40.0, &[]);
    assert!(bar_hi.contains(&TRAY_AMBER_COLOR));

    let num_hi = render_tray_icon_pixels(16, TrayIconStyle::Number, 92.0, 40.0, &[]);
    assert!(num_hi.contains(&TRAY_AMBER_COLOR));
    assert!(num_hi.contains(&0xFFFF_FFFF));
}

#[test]
fn tray_icon_high_cpu_tracks_configured_threshold() {
    let prev = tray_cpu_alert_threshold();
    set_tray_cpu_alert_threshold(65);
    assert!(tray_icon_high_cpu(65.0));
    assert!(!tray_icon_high_cpu(64.9));
    set_tray_cpu_alert_threshold(90);
    assert!(!tray_icon_high_cpu(80.0));
    assert!(tray_icon_high_cpu(90.0));
    set_tray_cpu_alert_threshold(prev);
}

#[test]
fn palette_shortcut_ignores_repeats_but_keeps_text_and_arrows() {
    let k = b'K' as usize;
    let repeat = 1 << 30;
    assert!(!repeated_activation(k, HotkeyConfig::CTRL, 1));
    assert!(repeated_activation(k, HotkeyConfig::CTRL, repeat));
    assert!(!repeated_activation(k, 0, repeat));
    assert!(!repeated_activation(0x28, 0, repeat));
    assert!(repeated_activation(13, 0, repeat));
}
