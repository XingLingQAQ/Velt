//! Pill window geometry and dock layout unit tests.
//!
//! Extracted from the parent module to keep production files focused.

use super::*;

#[test]
fn default_widget_position_uses_the_given_work_area_and_stays_on_screen() {
    let work = RECT {
        left: -1600,
        top: -120,
        right: 0,
        bottom: 900,
    };
    assert_eq!(default_position_in(work, 180, 36), (-196, 848));
    assert_eq!(default_position_in(work, 1598, 1020), (-1600, -120));
}

#[test]
fn widening_a_widget_near_the_right_edge_keeps_the_saved_monitor() {
    // SAFETY: no desktop changes; only query the work area containing (0, 0).
    let work = unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(monitor, &mut info).ok().unwrap();
        info.rcWork
    };
    for width in [40, 240, 360] {
        let pos = clamp_pos_to_nearest_monitor(work.right - 40, work.top, width, 32);
        assert_eq!(pos, ((work.right - width).max(work.left), work.top));
    }
}

#[test]
fn fullscreen_requires_the_monitor_client_not_a_maximized_or_oversized_frame() {
    let screen = RECT {
        left: -1920,
        top: -120,
        right: 0,
        bottom: 960,
    };
    let origin = POINT {
        x: screen.left,
        y: screen.top,
    };
    let full = RECT {
        right: 1920,
        bottom: 1080,
        ..Default::default()
    };
    let frame = WS_CAPTION.0 | WS_THICKFRAME.0;
    assert!(fullscreen_client(origin, full, screen, false, WS_POPUP.0));
    assert!(fullscreen_client(origin, full, screen, true, WS_POPUP.0));
    assert!(!fullscreen_client(origin, full, screen, true, frame));
    assert!(!fullscreen_client(
        origin,
        full,
        screen,
        true,
        WS_POPUP.0 | frame
    ));
    // Maximizing next to an auto-hidden taskbar can leave just one pixel free.
    for bottom in [1032, 1079, 1081] {
        assert!(!fullscreen_client(
            origin,
            RECT { bottom, ..full },
            screen,
            false,
            WS_POPUP.0
        ));
    }
    assert!(!fullscreen_client(
        POINT { x: -1919, ..origin },
        full,
        screen,
        false,
        WS_POPUP.0
    ));
}

#[test]
fn fullscreen_ignores_hidden_windows_and_distinguishes_identical_outer_rects()
-> windows_core::Result<()> {
    // SAFETY: only create transparent, non-activating test windows. Query them
    // directly rather than taking focus away from the user's foreground app.
    unsafe {
        let mon = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(mon, &mut mi).ok()?;
        let r = mi.rcMonitor;
        for (style, expected) in [
            (WS_POPUP, Some(mon)),
            (WS_POPUP | WS_CAPTION | WS_THICKFRAME, None),
        ] {
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
                w!("STATIC"),
                None,
                style,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                None,
                None,
                None,
                None,
            )?;
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA)?;
            let hidden = fullscreen_monitor(hwnd);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let detected = fullscreen_monitor(hwnd);
            DestroyWindow(hwnd)?;
            assert_eq!(hidden, None);
            assert_eq!(detected, expected);
        }
    }
    Ok(())
}

#[test]
fn isolated_window_uia_timeout_quarantines_old_workers_and_caps_retries() {
    let mut q = UiaRequests::default();
    let now = Instant::now();
    let first = q.begin(now).unwrap();
    assert!(q.begin(now).is_none());
    q.invalidate(); // changed shell
    let second = q.begin(now).unwrap();
    let late = now + std::time::Duration::from_secs(5);
    assert!(q.expire(late));
    assert!(q.begin(late).is_none());
    assert!(!q.finish(first, late));
    let third = q.begin(late).unwrap();
    assert!(!q.finish(second, late));
    assert!(q.finish(third, late));
    assert_eq!(q.running, 0);
    assert!(q.begin(late).is_some());
}

#[test]
fn uia_worker_pool_reuses_persistent_worker_and_caps_replacement() {
    let mut pool = UiaWorkerPool::default();
    let mut spawn_count = 0usize;
    let mut spawned_slots: Vec<Arc<UiaWorkerSlot>> = Vec::new();
    let make_job = |id| UiaJob {
        id,
        tray_raw: 1,
        tray_rect: RECT::default(),
        notify_seed: RECT::default(),
        legacy_task_list: None,
    };

    // First job spawns the primary persistent worker.
    assert!(
        pool.dispatch(make_job(1), |slot| {
            spawn_count += 1;
            spawned_slots.push(slot);
            Ok(())
        })
        .is_ok()
    );
    assert_eq!(spawn_count, 1);
    assert_eq!(pool.workers.len(), 1);

    // Once idle, subsequent jobs reuse the existing worker with 0 new spawns.
    {
        let mut st = spawned_slots[0].state.lock().unwrap();
        assert_eq!(st.pending.map(|j| j.id), Some(1));
        st.pending = None;
        st.busy = false;
    }
    assert!(
        pool.dispatch(make_job(2), |slot| {
            spawn_count += 1;
            spawned_slots.push(slot);
            Ok(())
        })
        .is_ok()
    );
    assert_eq!(spawn_count, 1);
    assert_eq!(pool.workers.len(), 1);
    assert_eq!(
        spawned_slots[0].state.lock().unwrap().pending.map(|j| j.id),
        Some(2)
    );

    // If primary worker is blocked (busy == true), at most 1 replacement is spawned.
    {
        let mut st = spawned_slots[0].state.lock().unwrap();
        st.pending = None;
        st.busy = true;
    }
    assert!(
        pool.dispatch(make_job(3), |slot| {
            spawn_count += 1;
            spawned_slots.push(slot);
            Ok(())
        })
        .is_ok()
    );
    assert_eq!(spawn_count, 2);
    assert_eq!(pool.workers.len(), 2);

    // If both workers are busy, no 3rd worker is ever spawned.
    {
        let mut st = spawned_slots[1].state.lock().unwrap();
        st.pending = None;
        st.busy = true;
    }
    assert!(
        pool.dispatch(make_job(4), |slot| {
            spawn_count += 1;
            spawned_slots.push(slot);
            Ok(())
        })
        .is_err()
    );
    assert_eq!(spawn_count, 2);

    // When the stuck worker eventually finishes, excess worker retires cleanly back to 1.
    {
        let mut st = spawned_slots[0].state.lock().unwrap();
        st.busy = false;
        st.pending = None;
    }
    assert!(pool.retire_if_excess(&spawned_slots[0]));
    assert_eq!(pool.workers.len(), 1);
    assert!(!spawned_slots[0].state.lock().unwrap().alive);
}

fn horizontal_geometry(width: i32, notify_start: i32, occupied: &[Range<i32>]) -> TaskbarGeometry {
    let tray_rect = RECT {
        left: 0,
        top: 1032,
        right: width,
        bottom: 1080,
    };
    TaskbarGeometry {
        tray_rect,
        notify_rect: RECT {
            left: notify_start,
            ..tray_rect
        },
        occupied_intervals: occupied.into(),
    }
}

fn assert_dock_clear(geom: &TaskbarGeometry, layout: TaskbarDockLayout) {
    let vertical =
        geom.tray_rect.bottom - geom.tray_rect.top > geom.tray_rect.right - geom.tray_rect.left;
    let check = |rect: (i32, i32, i32, i32)| {
        assert!(rect.2 > 0 && rect.3 > 0);
        assert!(rect.0 >= geom.tray_rect.left && rect.0 + rect.2 <= geom.tray_rect.right);
        assert!(rect.1 >= geom.tray_rect.top && rect.1 + rect.3 <= geom.tray_rect.bottom);
        assert!(!rects_overlap_i32(rect, geom.notify_rect));
        for interval in geom.occupied_intervals.iter() {
            let occupied = if vertical {
                RECT {
                    top: interval.start,
                    bottom: interval.end,
                    ..geom.tray_rect
                }
            } else {
                RECT {
                    left: interval.start,
                    right: interval.end,
                    ..geom.tray_rect
                }
            };
            assert!(!rects_overlap_i32(rect, occupied));
        }
    };
    match layout {
        TaskbarDockLayout::Single { rect } => check(rect),
        TaskbarDockLayout::Split { left, right } => {
            check(left);
            check(right);
            assert!(!rects_overlap_i32(
                left,
                RECT {
                    left: right.0,
                    top: right.1,
                    right: right.0 + right.2,
                    bottom: right.1 + right.3,
                }
            ));
        }
    }
}

#[test]
fn win10_uia_success_and_failure_reserve_leading_controls_at_multiple_dpis() {
    for dpi in [96, 120, 144, 192, 288] {
        let scale = |v: i32| v * dpi / 96;
        let tray = RECT {
            left: scale(-1920),
            top: scale(1040),
            right: 0,
            bottom: scale(1080),
        };
        let task_list = RECT {
            left: scale(-1560),
            right: scale(-250),
            ..tray
        };
        let controls = [
            (
                RECT {
                    left: scale(-1150),
                    right: scale(-840),
                    ..tray
                },
                false,
            ),
            (
                RECT {
                    left: scale(-1560),
                    right: scale(-1300),
                    ..tray
                },
                false,
            ),
        ];
        let mut notify = RECT {
            left: scale(-220),
            ..tray
        };
        let detected = taskbar_control_intervals(tray, &mut notify, &controls);
        assert_eq!(detected.as_ref().unwrap().len(), 2);
        let occupied = occupied_taskbar_intervals(tray, detected, Some(task_list)).unwrap();
        assert_eq!(
            &*occupied,
            std::slice::from_ref(&(scale(-1920)..scale(-840)))
        );
        let geom = TaskbarGeometry {
            tray_rect: tray,
            notify_rect: notify,
            occupied_intervals: occupied,
        };
        for side in [TaskbarDockSide::Left, TaskbarDockSide::Right] {
            let plan =
                compute_taskbar_dock_layout(&geom, scale(320), scale(38), None, side).unwrap();
            assert_dock_clear(&geom, plan);
            let TaskbarDockLayout::Single { rect } = plan else {
                panic!("expected single")
            };
            let expected_x = match side {
                TaskbarDockSide::Left => scale(-840) + TASKBAR_GAP,
                TaskbarDockSide::Right => notify.left - TASKBAR_GAP - scale(320),
                TaskbarDockSide::Center => unreachable!(),
            };
            assert_eq!(rect.0, expected_x);
        }
        for detected in [None, Some(Vec::new())] {
            let fallback = occupied_taskbar_intervals(tray, detected, Some(task_list)).unwrap();
            assert_eq!(
                &*fallback,
                std::slice::from_ref(&(tray.left..task_list.right))
            );
            let blocked = TaskbarGeometry {
                occupied_intervals: fallback,
                ..geom.clone()
            };
            let plan = compute_taskbar_dock_layout(
                &blocked,
                scale(320),
                scale(38),
                None,
                TaskbarDockSide::Left,
            );
            let slot_w = scale(30) - 2 * TASKBAR_GAP;
            if slot_w < 24 {
                assert!(plan.is_none());
            } else {
                let plan = plan.unwrap();
                assert_dock_clear(&blocked, plan);
                let TaskbarDockLayout::Single { rect } = plan else {
                    panic!("expected single")
                };
                assert_eq!(rect.0, task_list.right + TASKBAR_GAP);
                assert_eq!(rect.2, slot_w);
            }
        }
        assert!(occupied_taskbar_intervals(tray, None, None).is_none());
    }
}

#[test]
fn uia_notification_boundary_is_order_independent_and_controls_are_clipped() {
    let tray = RECT {
        left: 0,
        top: 1000,
        right: 1920,
        bottom: 1080,
    };
    let controls = [
        (
            RECT {
                left: 1700,
                right: 1750,
                ..tray
            },
            false,
        ),
        (
            RECT {
                left: -20,
                right: 100,
                top: 990,
                bottom: 1100,
            },
            false,
        ),
        (
            RECT {
                left: 750,
                right: 800,
                ..tray
            },
            false,
        ),
        (
            RECT {
                left: 800,
                right: 850,
                ..tray
            },
            false,
        ),
        (
            RECT {
                left: 1650,
                right: 1920,
                ..tray
            },
            true,
        ),
        (
            RECT {
                top: 800,
                bottom: 900,
                ..tray
            },
            false,
        ),
        (
            RECT {
                left: 2000,
                right: 2100,
                ..tray
            },
            false,
        ),
    ];
    let mut notify = RECT { left: 1800, ..tray };
    let intervals = taskbar_control_intervals(tray, &mut notify, &controls).unwrap();
    assert_eq!(notify.left, 1650);
    assert_eq!(intervals, vec![0..100, 750..850]);
    let mut reversed = controls;
    reversed.reverse();
    let mut reversed_notify = RECT { left: 1800, ..tray };
    assert_eq!(
        taskbar_control_intervals(tray, &mut reversed_notify, &reversed).unwrap(),
        intervals,
    );
    assert_eq!(reversed_notify, notify);
}

#[test]
fn occupied_intervals_merge_only_overlaps_and_gaps_smaller_than_safety_gap() {
    let mut intervals = vec![500..550, 200..240, 10..50, 45..80, 247..300, 308..400];
    merge_taskbar_intervals(&mut intervals);
    assert_eq!(intervals, vec![10..80, 200..300, 308..400, 500..550]);
}

#[test]
fn small_taskbars_and_one_slot_never_produce_overlapping_split_pills() {
    let mut geom = horizontal_geometry(400, 300, &[]);
    geom.tray_rect.top = 1056;
    geom.notify_rect.top = 1056;
    for side in [TaskbarDockSide::Left, TaskbarDockSide::Right] {
        let plan = compute_taskbar_dock_layout(&geom, 500, 38, Some(((180, 38), (180, 38))), side)
            .unwrap();
        let TaskbarDockLayout::Single { rect } = plan else {
            panic!("one slot cannot become two overlapping pills");
        };
        assert_eq!(rect, (8, 1060, 284, 16));
        assert_dock_clear(&geom, plan);
    }
}

struct DpiHandler(Rc<RefCell<Vec<(u32, u32)>>>);
impl PillHandler for DpiHandler {
    fn on_pill_paint(&mut self, _: HWND) {}
    fn on_pill_dpi_changed(&mut self, _: HWND, dpi: u32) {
        self.0.borrow_mut().push((dpi, 0));
    }
    fn on_pill_size(&mut self, _: HWND, w: u32, h: u32) {
        self.0.borrow_mut().push((w, h));
    }
    fn on_pill_double_click(&mut self) {}
    fn on_pill_moved(&mut self, _: i32, _: i32) {}
    fn on_pill_right_click(&mut self, _: HWND) {}
    fn is_pill_locked(&self) -> bool {
        false
    }
}

#[test]
fn showing_an_iconic_pill_restores_it() -> windows_core::Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWMINNOACTIVE;
    let hwnd = create_pill_window(160, 40, None, 100, DpiHandler(Default::default()))?;
    // SAFETY: Only the test-owned non-activating widget is minimized and restored.
    let (minimized, restored) = unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
        let minimized = IsIconic(hwnd).as_bool() && IsWindowVisible(hwnd).as_bool();
        set_pill_visible(hwnd, true);
        let restored = !IsIconic(hwnd).as_bool() && IsWindowVisible(hwnd).as_bool();
        (minimized, restored)
    };
    destroy_pill_window(hwnd);
    assert!(minimized);
    assert!(restored);
    Ok(())
}

#[test]
fn nested_pill_dpi_and_size_updates_are_delivered_after_outer_borrow() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let hwnd = create_pill_window(160, 40, None, 100, DpiHandler(events.clone())).unwrap();
    // SAFETY: the test owns a live pill whose GWLP_USERDATA retains its PillState.
    let state = unsafe { &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const PillState) };
    events.borrow_mut().clear();
    state.with_handler(hwnd, |_| {
        for dpi in [144, 192] {
            state.pending_dpi.set(Some(dpi));
            state.pending_size.set(Some((dpi * 2, dpi / 2)));
            state.flush_updates(hwnd);
        }
        assert!(events.borrow().is_empty());
    });
    assert_eq!(&*events.borrow(), &[(192, 0), (384, 96)]);
    assert!(state.pending_dpi.get().is_none());
    assert!(state.pending_size.get().is_none());
    events.borrow_mut().clear();
    let suggested = RECT {
        left: 100,
        top: 100,
        right: 300,
        bottom: 150,
    };
    state.with_handler(hwnd, |_| {
        // SAFETY: the test owns hwnd; suggested remains live throughout synchronous nested dispatch.
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::SendMessageW(
                hwnd,
                WM_DPICHANGED,
                Some(WPARAM(144 | (144 << 16))),
                Some(LPARAM(std::ptr::from_ref(&suggested) as isize)),
            );
        }
        assert!(events.borrow().is_empty());
    });
    // SAFETY: hwnd remains live until the test explicitly destroys it below.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    assert_eq!(&*events.borrow(), &[(dpi, 0), (200, 50)]);
    destroy_pill_window(hwnd);
}

struct DestroyingHandler {
    dropped: Rc<Cell<bool>>,
    destroy_during_creation: bool,
}

impl Drop for DestroyingHandler {
    fn drop(&mut self) {
        self.dropped.set(true);
    }
}

impl PillHandler for DestroyingHandler {
    fn on_pill_paint(&mut self, _: HWND) {}
    fn on_pill_dpi_changed(&mut self, hwnd: HWND, _: u32) {
        if self.destroy_during_creation {
            destroy_pill_window(hwnd);
            assert!(!self.dropped.get());
        }
    }
    fn on_pill_double_click(&mut self) {}
    fn on_pill_moved(&mut self, _: i32, _: i32) {}
    fn on_pill_right_click(&mut self, hwnd: HWND) {
        // SAFETY: hwnd is this test's live pill; nested paint must not reborrow the handler.
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::SendMessageW(hwnd, WM_PAINT, None, None);
        }
        destroy_pill_window(hwnd);
        assert!(!self.dropped.get());
    }
    fn is_pill_locked(&self) -> bool {
        false
    }
}

#[test]
fn destruction_waits_for_constructor_and_outer_callback() {
    for during_creation in [true, false] {
        let dropped = Rc::new(Cell::new(false));
        let result = create_pill_window(
            160,
            40,
            None,
            100,
            DestroyingHandler {
                dropped: dropped.clone(),
                destroy_during_creation: during_creation,
            },
        );
        if during_creation {
            assert!(result.is_err());
        } else {
            let hwnd = result.expect("create test pill");
            assert!(!dropped.get());
            // SAFETY: This test owns hwnd; the callback synchronously destroys it.
            unsafe {
                windows::Win32::UI::WindowsAndMessaging::SendMessageW(
                    hwnd,
                    WM_RBUTTONUP,
                    None,
                    None,
                );
            }
        }
        assert!(dropped.get());
    }
}

fn rects_overlap_i32(a: (i32, i32, i32, i32), b: RECT) -> bool {
    let (ax, ay, aw, ah) = a;
    ax < b.right && ax + aw > b.left && ay < b.bottom && ay + ah > b.top
}

#[test]
fn win11_centered_icons_select_opposite_slots_at_multiple_dpis() {
    for dpi in [96, 120, 144, 192, 288] {
        for origin in [0, -2340] {
            let scale = |v: i32| v * dpi / 96;
            let x = |v: i32| scale(v + origin);
            let tray = RECT {
                left: x(0),
                top: scale(1032),
                right: x(2340),
                bottom: scale(1080),
            };
            let mut notify = RECT {
                left: x(2062),
                ..tray
            };
            let controls = [
                (
                    RECT {
                        left: x(750),
                        right: x(1591),
                        ..tray
                    },
                    false,
                ),
                (
                    RECT {
                        right: x(160),
                        ..tray
                    },
                    false,
                ),
            ];
            let detected = taskbar_control_intervals(tray, &mut notify, &controls);
            let geom = TaskbarGeometry {
                tray_rect: tray,
                notify_rect: notify,
                occupied_intervals: occupied_taskbar_intervals(tray, detected, None).unwrap(),
            };
            assert_eq!(geom.occupied_intervals.len(), 2);
            for side in [TaskbarDockSide::Left, TaskbarDockSide::Right] {
                let plan = compute_taskbar_dock_layout(
                    &geom,
                    scale(320),
                    scale(38),
                    Some(((scale(160), scale(38)), (scale(180), scale(38)))),
                    side,
                )
                .unwrap();
                let TaskbarDockLayout::Single { rect } = plan else {
                    panic!("expected single")
                };
                assert_eq!(
                    rect.0,
                    match side {
                        TaskbarDockSide::Left => x(160) + TASKBAR_GAP,
                        TaskbarDockSide::Right => x(2062) - TASKBAR_GAP - scale(320),
                        TaskbarDockSide::Center => unreachable!(),
                    }
                );
                assert_dock_clear(&geom, plan);
            }
        }
    }
}

#[test]
fn centered_taskbar_keeps_the_selected_side_when_only_the_other_side_fits_full_width() {
    for dpi in [96, 120, 144, 192, 288] {
        let scale = |v: i32| v * dpi / 96;
        for origin in [0, -1920] {
            let x = |v| scale(v + origin);
            for (icons_left, icons_right) in [(750, 1700), (300, 1200)] {
                let geom = TaskbarGeometry {
                    tray_rect: RECT {
                        left: x(0),
                        right: x(1920),
                        top: 0,
                        bottom: scale(48),
                    },
                    notify_rect: RECT {
                        left: x(1850),
                        right: x(1920),
                        top: 0,
                        bottom: scale(48),
                    },
                    occupied_intervals: Arc::from([x(0)..x(160), x(icons_left)..x(icons_right)]),
                };
                for split in [
                    None,
                    Some(((scale(160), scale(38)), (scale(180), scale(38)))),
                ] {
                    for side in [TaskbarDockSide::Left, TaskbarDockSide::Right] {
                        let plan =
                            compute_taskbar_dock_layout(&geom, scale(320), scale(38), split, side)
                                .unwrap();
                        let TaskbarDockLayout::Single {
                            rect: (px, _, width, _),
                        } = plan
                        else {
                            panic!("a usable preferred slot must not move across the task buttons");
                        };
                        match side {
                            TaskbarDockSide::Left => {
                                assert_eq!(px, x(160) + TASKBAR_GAP);
                                assert!(px + width <= x(icons_left) - TASKBAR_GAP);
                            }
                            TaskbarDockSide::Right => {
                                assert!(px >= x(icons_right) + TASKBAR_GAP);
                                assert_eq!(px + width, x(1850) - TASKBAR_GAP);
                            }
                            TaskbarDockSide::Center => unreachable!(),
                        }
                        assert_dock_clear(&geom, plan);
                    }
                }
            }
        }
    }
}

#[test]
fn win11_left_aligned_icons_respect_slot_alignment_for_both_preferences() {
    let geom = horizontal_geometry(1920, 1680, std::slice::from_ref(&(8..920)));
    for (side, expected_x) in [(TaskbarDockSide::Left, 928), (TaskbarDockSide::Right, 1352)] {
        let plan = compute_taskbar_dock_layout(&geom, 320, 38, Some(((160, 38), (180, 38))), side)
            .unwrap();
        assert_eq!(
            plan,
            TaskbarDockLayout::Single {
                rect: (expected_x, 1037, 320, 38)
            }
        );
        assert_dock_clear(&geom, plan);
    }
}

#[test]
fn preferred_outer_slots_take_priority_over_a_wider_middle_slot() {
    let geom = horizontal_geometry(2000, 1900, &[0..160, 250..500, 900..1700]);
    for (side, expected_x, expected_w) in [
        (TaskbarDockSide::Left, 168, 74),
        (TaskbarDockSide::Right, 1708, 184),
    ] {
        let plan = compute_taskbar_dock_layout(&geom, 320, 38, Some(((160, 38), (180, 38))), side)
            .unwrap();
        assert_eq!(
            plan,
            TaskbarDockLayout::Single {
                rect: (expected_x, 1037, expected_w, 38)
            }
        );
        assert_dock_clear(&geom, plan);
    }
    let exact = horizontal_geometry(1000, 900, std::slice::from_ref(&(0..564)));
    let plan = compute_taskbar_dock_layout(&exact, 320, 38, None, TaskbarDockSide::Left).unwrap();
    assert_eq!(
        plan,
        TaskbarDockLayout::Single {
            rect: (572, 1037, 320, 38)
        }
    );
    assert_dock_clear(&exact, plan);
}

#[test]
fn taskbar_dock_splits_into_distinct_slots_before_narrowing() {
    let geom = horizontal_geometry(1366, 1250, &[0..80, 260..700, 880..1000]);
    for side in [TaskbarDockSide::Left, TaskbarDockSide::Right] {
        let plan = compute_taskbar_dock_layout(&geom, 360, 38, Some(((160, 38), (180, 38))), side)
            .unwrap();
        assert_eq!(
            plan,
            TaskbarDockLayout::Split {
                left: (88, 1037, 160, 38),
                right: (1062, 1037, 180, 38),
            }
        );
        assert_dock_clear(&geom, plan);

        let single = compute_taskbar_dock_layout(&geom, 360, 38, None, side).unwrap();
        assert_eq!(
            single,
            TaskbarDockLayout::Single {
                rect: match side {
                    TaskbarDockSide::Left => (88, 1037, 164, 38),
                    TaskbarDockSide::Right => (1008, 1037, 234, 38),
                    TaskbarDockSide::Center => unreachable!(),
                }
            }
        );
        assert_dock_clear(&geom, single);
    }
    let crushed = horizontal_geometry(1024, 880, &[0..30, 30..850]);
    for side in [TaskbarDockSide::Left, TaskbarDockSide::Right] {
        assert!(
            compute_taskbar_dock_layout(&crushed, 360, 38, Some(((160, 38), (180, 38))), side,)
                .is_none()
        );
    }
}

#[test]
fn taskbar_edge_detects_vertical_vs_horizontal_orientation() {
    assert!(TaskbarEdge::from_appbar_edge(ABE_LEFT).is_vertical());
    assert!(TaskbarEdge::from_appbar_edge(ABE_RIGHT).is_vertical());
    assert!(!TaskbarEdge::from_appbar_edge(ABE_TOP).is_vertical());
    assert!(!TaskbarEdge::from_appbar_edge(ABE_BOTTOM).is_vertical());
}

#[test]
fn vertical_win10_docking_preserves_leading_controls_and_legacy_fallback() {
    for dpi in [96, 120, 144, 192, 288] {
        let scale = |v: i32| v * dpi / 96;
        for x in [-68, 1852] {
            let tray = RECT {
                left: scale(x),
                top: 0,
                right: scale(x + 68),
                bottom: scale(1080),
            };
            let task_list = RECT {
                top: scale(150),
                bottom: scale(890),
                ..tray
            };
            let mut notify = RECT {
                top: scale(900),
                ..tray
            };
            let controls = [
                (
                    RECT {
                        top: scale(200),
                        bottom: scale(820),
                        ..tray
                    },
                    false,
                ),
                (
                    RECT {
                        top: scale(150),
                        bottom: scale(180),
                        ..tray
                    },
                    false,
                ),
            ];
            let detected = taskbar_control_intervals(tray, &mut notify, &controls);
            let occupied = occupied_taskbar_intervals(tray, detected, Some(task_list)).unwrap();
            assert_eq!(&*occupied, std::slice::from_ref(&(0..scale(820))));
            let geom = TaskbarGeometry {
                tray_rect: tray,
                notify_rect: notify,
                occupied_intervals: occupied,
            };
            for side in [TaskbarDockSide::Left, TaskbarDockSide::Right] {
                let plan =
                    compute_taskbar_dock_layout(&geom, scale(54), scale(180), None, side).unwrap();
                let TaskbarDockLayout::Single { rect } = plan else {
                    panic!("expected single")
                };
                assert_eq!(rect.1, scale(820) + TASKBAR_GAP);
                assert_eq!(rect.3, scale(80) - 2 * TASKBAR_GAP);
                assert_dock_clear(&geom, plan);
            }
            let blocked = TaskbarGeometry {
                occupied_intervals: occupied_taskbar_intervals(tray, None, Some(task_list))
                    .unwrap(),
                ..geom
            };
            assert!(
                compute_taskbar_dock_layout(
                    &blocked,
                    scale(54),
                    scale(180),
                    None,
                    TaskbarDockSide::Right,
                )
                .is_none()
            );
        }
    }
}

#[test]
fn vertical_slots_use_the_y_axis_and_align_to_the_selected_end() {
    let tray = RECT {
        left: -68,
        top: -1080,
        right: 0,
        bottom: 0,
    };
    let geom = TaskbarGeometry {
        tray_rect: tray,
        notify_rect: RECT { top: -180, ..tray },
        occupied_intervals: Arc::from([-1080..-1000, -700..-400]),
    };
    for (side, expected_y) in [
        (TaskbarDockSide::Left, -992),
        (TaskbarDockSide::Right, -320),
    ] {
        let plan = compute_taskbar_dock_layout(&geom, 54, 132, None, side).unwrap();
        assert_eq!(
            plan,
            TaskbarDockLayout::Single {
                rect: (-61, expected_y, 54, 132)
            }
        );
        assert_dock_clear(&geom, plan);
    }
}

#[test]
fn win11_centered_taskbar_left_and_right_ignore_wide_seed_and_host_containers() {
    let tray = RECT {
        left: 0,
        top: 1032,
        right: 1920,
        bottom: 1080,
    };
    // Stale/over-wide Win32 TrayNotifyWnd seed that starts far to the left of the real tray icons.
    let mut notify = RECT { left: 1250, ..tray };
    let controls = [
        // Wide XAML taskbar host wrapping Start + Search + App icons (must be excluded).
        (
            RECT {
                left: 0,
                right: 1200,
                ..tray
            },
            false,
        ),
        // Actual centered Start, Search, and App icons (600..1100).
        (
            RECT {
                left: 600,
                right: 648,
                ..tray
            },
            false,
        ),
        (
            RECT {
                left: 652,
                right: 840,
                ..tray
            },
            false,
        ),
        (
            RECT {
                left: 844,
                right: 1100,
                ..tray
            },
            false,
        ),
        // Wide XAML notification host container spanning empty space (must be excluded).
        (
            RECT {
                left: 1250,
                right: 1920,
                ..tray
            },
            true,
        ),
        // Actual visible notification controls: chevron `^`, IME, clock (1700..1920).
        (
            RECT {
                left: 1700,
                right: 1732,
                ..tray
            },
            true,
        ),
        (
            RECT {
                left: 1736,
                right: 1920,
                ..tray
            },
            true,
        ),
    ];

    let detected = taskbar_control_intervals(tray, &mut notify, &controls);
    assert_eq!(notify.left, 1700);
    // Win11 has no legacy Win10 task list (None), so the left free slot (0..600) is preserved.
    let occupied = occupied_taskbar_intervals(tray, detected, None).unwrap();
    assert_eq!(&*occupied, std::slice::from_ref(&(600..1100)));

    let geom = TaskbarGeometry {
        tray_rect: tray,
        notify_rect: notify,
        occupied_intervals: occupied,
    };

    // Left docks at the true left free slot (left of Start button).
    let left_plan =
        compute_taskbar_dock_layout(&geom, 320, 38, None, TaskbarDockSide::Left).unwrap();
    assert_dock_clear(&geom, left_plan);
    assert_eq!(
        left_plan,
        TaskbarDockLayout::Single {
            rect: (TASKBAR_GAP, 1037, 320, 38)
        }
    );

    // Right docks flush against the real system tray chevron (`1700 - 8 - 320 = 1372`).
    let right_plan =
        compute_taskbar_dock_layout(&geom, 320, 38, None, TaskbarDockSide::Right).unwrap();
    assert_dock_clear(&geom, right_plan);
    assert_eq!(
        right_plan,
        TaskbarDockLayout::Single {
            rect: (1700 - TASKBAR_GAP - 320, 1037, 320, 38)
        }
    );
}

#[test]
fn custom_toolbar_span_is_reserved_and_crowded_taskbar_still_shows_pill() {
    let tray = RECT {
        left: 0,
        top: 1032,
        right: 1200,
        bottom: 1080,
    };
    let notify = RECT {
        left: 1040,
        top: 1032,
        right: 1200,
        bottom: 1080,
    };
    let geom = TaskbarGeometry {
        tray_rect: tray,
        notify_rect: notify,
        occupied_intervals: Arc::from(vec![
            0..760,   // Start + task buttons
            860..960, // custom Links toolbar
        ]),
    };
    let plan = compute_taskbar_dock_layout(&geom, 320, 38, None, TaskbarDockSide::Left).unwrap();
    assert_dock_clear(&geom, plan);
    let TaskbarDockLayout::Single { rect } = plan else {
        unreachable!()
    };
    assert_eq!(rect.0, 768);
    assert_eq!(rect.2, 84);

    // Even when every slot is below the normal 48px minimum, the widest
    // remaining slot still hosts the readout instead of hiding the window.
    let crowded = TaskbarGeometry {
        tray_rect: RECT {
            left: 0,
            top: 1032,
            right: 500,
            bottom: 1080,
        },
        notify_rect: RECT {
            left: 470,
            top: 1032,
            right: 500,
            bottom: 1080,
        },
        occupied_intervals: std::iter::once(0..420).collect(),
    };
    let plan = compute_taskbar_dock_layout(&crowded, 200, 38, None, TaskbarDockSide::Left).unwrap();
    let TaskbarDockLayout::Single { rect } = plan else {
        unreachable!()
    };
    assert_eq!(rect.0, 428);
    assert_eq!(rect.2, 34);
}

#[test]
fn animated_clip_keeps_hwnd_fixed_and_ignores_input_until_settled() {
    use windows::Win32::Graphics::Gdi::{GetWindowRgnBox, UpdateWindow};
    use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

    struct TestPill {
        blocked: Rc<Cell<bool>>,
        actions: Rc<Cell<u32>>,
        paints: Rc<Cell<u32>>,
    }
    impl PillHandler for TestPill {
        fn on_pill_dpi_changed(&mut self, _: HWND, _: u32) {}
        fn on_pill_paint(&mut self, _: HWND) {
            self.paints.set(self.paints.get() + 1);
        }
        fn on_pill_double_click(&mut self) {
            self.actions.set(self.actions.get() + 1);
        }
        fn on_pill_moved(&mut self, _: i32, _: i32) {}
        fn on_pill_right_click(&mut self, _: HWND) {
            self.actions.set(self.actions.get() + 1);
        }
        fn is_pill_locked(&self) -> bool {
            false
        }
        fn pill_input_blocked(&self) -> bool {
            self.blocked.get()
        }
    }

    let blocked = Rc::new(Cell::new(true));
    let actions = Rc::new(Cell::new(0));
    let paints = Rc::new(Cell::new(0));
    let hwnd = create_pill_window(
        230,
        148,
        None,
        100,
        TestPill {
            blocked: blocked.clone(),
            actions: actions.clone(),
            paints: paints.clone(),
        },
    )
    .unwrap();
    struct Owned(HWND);
    impl Drop for Owned {
        fn drop(&mut self) {
            destroy_pill_window(self.0);
        }
    }
    let _owned = Owned(hwnd);
    let bounds = || {
        let mut r = RECT::default();
        // SAFETY: hwnd is the live window created by this test.
        unsafe {
            GetWindowRect(hwnd, &mut r).unwrap();
        }
        r
    };
    let region = || {
        let mut r = RECT::default();
        // SAFETY: hwnd is live and r is a writable stack RECT.
        assert_ne!(unsafe { GetWindowRgnBox(hwnd, &mut r) }.0, 0);
        (r.left, r.top, r.right, r.bottom)
    };
    let before = bounds();
    let (w, h) = (before.right - before.left, before.bottom - before.top);
    for (dw, dh) in [(30, 90), (15, 45), (0, 0)] {
        apply_animated_pill_region(hwnd, dw, dh, w - dw, h - dh, 10);
        assert_eq!(region(), (dw, dh, w, h));
        let current = bounds();
        assert_eq!(
            (current.left, current.top, current.right, current.bottom),
            (before.left, before.top, before.right, before.bottom)
        );
    }
    for msg in [WM_LBUTTONDOWN, WM_LBUTTONDBLCLK, WM_RBUTTONUP] {
        // SAFETY: synchronous input to this test's window only.
        unsafe {
            SendMessageW(hwnd, msg, None, None);
        }
    }
    assert!(!pill_is_dragging(hwnd));
    assert_eq!(actions.get(), 0);

    sync_pill_exact_rect(
        hwnd,
        before.left + 30,
        before.top + 90,
        w - 30,
        h - 90,
        false,
    );
    apply_pill_region(hwnd, w - 30, h - 90, 10);
    blocked.set(false);
    let after = bounds();
    assert_eq!((after.right, after.bottom), (before.right, before.bottom));
    assert_eq!(region(), (0, 0, w - 30, h - 90));
    set_pill_visible(hwnd, true);
    // SAFETY: messages and updates go to the test window, which is never activated.
    unsafe {
        SendMessageW(hwnd, WM_LBUTTONDBLCLK, None, None);
        SendMessageW(hwnd, WM_RBUTTONUP, None, None);
        crate::invalidate(hwnd);
        let _ = UpdateWindow(hwnd);
    }
    assert_eq!(actions.get(), 2);
    let painted = paints.get();
    assert!(painted > 0);
    apply_pill_region(hwnd, w - 30, h - 90, 10);
    // SAFETY: hwnd is still owned by this test; a cached region must not invalidate again.
    unsafe {
        let _ = UpdateWindow(hwnd);
    }
    assert_eq!(paints.get(), painted);
}

struct StackingWindow(HWND);

impl StackingWindow {
    fn new(x: i32) -> windows_core::Result<Self> {
        let hwnd = create_pill_window(60, 24, Some((x, 40)), 100, DpiHandler(Default::default()))?;
        set_pill_visible(hwnd, true);
        Ok(Self(hwnd))
    }

    fn raise(&self) -> windows_core::Result<()> {
        // SAFETY: Only raises a temporary non-activating test window.
        unsafe {
            SetWindowPos(
                self.0,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        }
    }
}

impl Drop for StackingWindow {
    fn drop(&mut self) {
        destroy_pill_window(self.0);
    }
}

#[test]
fn pill_retries_after_end_paint_without_another_sample() -> windows_core::Result<()> {
    use windows::Win32::Graphics::Gdi::UpdateWindow;
    struct RetryOnce(Rc<Cell<u32>>);
    impl PillHandler for RetryOnce {
        fn on_pill_paint(&mut self, _: HWND) {
            self.0.set(self.0.get() + 1);
        }
        fn take_pill_retry_paint(&mut self) -> bool {
            self.0.get() == 1
        }
        fn on_pill_dpi_changed(&mut self, _: HWND, _: u32) {}
        fn on_pill_double_click(&mut self) {}
        fn on_pill_moved(&mut self, _: i32, _: i32) {}
        fn on_pill_right_click(&mut self, _: HWND) {}
        fn is_pill_locked(&self) -> bool {
            true
        }
    }
    let paints = Rc::new(Cell::new(0));
    let pill = StackingWindow(create_pill_window(
        60,
        24,
        None,
        100,
        RetryOnce(paints.clone()),
    )?);
    set_pill_visible(pill.0, true);
    crate::invalidate(pill.0);
    // SAFETY: Dispatch paints synchronously to our own non-activating test window.
    unsafe {
        for _ in 0..3 {
            let _ = UpdateWindow(pill.0);
        }
    }
    assert_eq!(paints.get(), 2);
    Ok(())
}

#[test]
fn ensure_above_taskbar_inserts_just_above_reference_without_covering_higher_topmost()
-> windows_core::Result<()> {
    let readout = StackingWindow::new(20)?;
    let tray = StackingWindow::new(100)?;
    let menu = StackingWindow::new(180)?;
    readout.raise()?;
    tray.raise()?;
    menu.raise()?;
    sync_taskbar_pill_rect(readout.0, 24, 40, 60, 24);
    assert!(!is_window_above(readout.0, tray.0));
    assert!(is_window_above(menu.0, tray.0));

    assert!(ensure_above_taskbar(readout.0, tray.0));
    assert!(is_window_above(readout.0, tray.0));
    assert!(
        is_window_above(menu.0, readout.0),
        "readout must stay below higher topmost popups/menus"
    );
    // Already above tray: second call is a no-op.
    assert!(!ensure_above_taskbar(readout.0, tray.0));

    // Hidden readout must not be touched.
    set_pill_visible(readout.0, false);
    assert!(!ensure_above_taskbar(readout.0, tray.0));
    Ok(())
}

#[test]
fn taskbar_topmost_guard_rebinds_when_a_secondary_returns_and_the_fallback_is_still_live()
-> windows_core::Result<()> {
    let readout = StackingWindow::new(20)?;
    let primary = StackingWindow::new(100)?;
    let secondary = StackingWindow::new(180)?;
    let mut guard = TaskbarTopmostGuard::default();
    guard.sync(readout.0, primary.0);
    let foreground = guard.foreground.as_ref().unwrap().0;
    let capture = guard.capture.as_ref().unwrap().1.0;
    assert_eq!(TASKBAR_PAIR.get(), Some((readout.0, primary.0)));

    // Both trays remain valid and belong to the same process, just like Explorer.
    guard.sync(readout.0, secondary.0);
    assert_eq!(TASKBAR_PAIR.get(), Some((readout.0, secondary.0)));
    assert_eq!(guard.foreground.as_ref().unwrap().0, foreground);
    assert_eq!(guard.capture.as_ref().unwrap().1.0, capture);
    for event in [EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_CAPTUREEND] {
        readout.raise()?;
        secondary.raise()?;
        primary.raise()?;
        // SAFETY: Invoke the real callback on its installing thread with test-owned windows.
        unsafe {
            let hook = if event == EVENT_SYSTEM_FOREGROUND {
                foreground
            } else {
                capture
            };
            taskbar_topmost_win_event_proc(hook, event, secondary.0, 0, 0, 0, 0);
        }
        assert!(is_window_above(readout.0, secondary.0));
        assert!(is_window_above(primary.0, readout.0));
    }
    guard.clear();
    assert!(guard.foreground.is_none() && guard.capture.is_none());
    assert!(TASKBAR_PAIR.get().is_none());
    guard.sync(readout.0, primary.0);
    drop(guard);
    assert!(TASKBAR_PAIR.get().is_none());
    Ok(())
}

#[test]
fn taskbar_monitor_selection_keeps_primary_pinned_and_never_falls_back_to_secondary() {
    let primary_hwnd = HWND(0x1010 as *mut c_void);
    let left_secondary_hwnd = HWND(0x2020 as *mut c_void);
    let right_secondary_hwnd = HWND(0x3030 as *mut c_void);

    // Secondary monitor sits at negative X to the left of primary (common multi-monitor layout).
    let mut entries = vec![
        TaskbarWindowEntry {
            hwnd: right_secondary_hwnd,
            is_shell_tray: false,
            primary_monitor: false,
            left: 2560,
            top: 0,
        },
        TaskbarWindowEntry {
            hwnd: left_secondary_hwnd,
            is_shell_tray: false,
            primary_monitor: false,
            left: -1920,
            top: 148,
        },
        TaskbarWindowEntry {
            hwnd: primary_hwnd,
            is_shell_tray: true,
            primary_monitor: true,
            left: 0,
            top: 0,
        },
    ];
    assert_eq!(select_taskbar_window(&mut entries, 0), Some(primary_hwnd));
    assert_eq!(
        select_taskbar_window(&mut entries, 1),
        Some(left_secondary_hwnd)
    );
    assert_eq!(
        select_taskbar_window(&mut entries, 2),
        Some(right_secondary_hwnd)
    );
    // Out-of-range secondary index falls back to primary (e.g. monitor unplugged).
    assert_eq!(select_taskbar_window(&mut entries, 3), Some(primary_hwnd));

    // If the primary taskbar is temporarily missing, monitor 0 must NOT jump to secondary.
    let mut secondary_only = vec![TaskbarWindowEntry {
        hwnd: left_secondary_hwnd,
        is_shell_tray: false,
        primary_monitor: false,
        left: -1920,
        top: 148,
    }];
    assert_eq!(select_taskbar_window(&mut secondary_only, 0), None);
    assert_eq!(
        select_taskbar_window(&mut secondary_only, 1),
        Some(left_secondary_hwnd)
    );

    // Slot 0 stays reserved when Start temporarily hides the primary taskbar.
    let mut no_primary: Vec<_> = entries
        .iter()
        .copied()
        .filter(|e| !e.is_primary())
        .collect();
    assert_eq!(taskbar_slot_count(&entries), 3);
    assert_eq!(taskbar_slot_count(&no_primary), 3);
    assert_eq!(taskbar_slot_count(&[]), 1);
    assert_eq!(select_taskbar_window(&mut no_primary, 0), None);
    assert_eq!(
        select_taskbar_window(&mut no_primary, 1),
        Some(left_secondary_hwnd)
    );
    assert_eq!(
        select_taskbar_window(&mut no_primary, 2),
        Some(right_secondary_hwnd)
    );
    assert_eq!(select_taskbar_window(&mut no_primary, 3), None);

    // Shell_TrayWnd always beats Shell_SecondaryTrayWnd even if primary_monitor flags collide.
    let mut colliding = vec![
        TaskbarWindowEntry {
            hwnd: left_secondary_hwnd,
            is_shell_tray: false,
            primary_monitor: true,
            left: -1920,
            top: 0,
        },
        TaskbarWindowEntry {
            hwnd: primary_hwnd,
            is_shell_tray: true,
            primary_monitor: true,
            left: 0,
            top: 0,
        },
    ];
    assert_eq!(select_taskbar_window(&mut colliding, 0), Some(primary_hwnd));
}
