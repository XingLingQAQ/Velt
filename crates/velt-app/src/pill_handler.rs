//! PillHandler callbacks for the floating pill and taskbar widget windows.

use super::*;

impl PillHandler for AppPillHandler {
    fn on_pill_paint(&mut self, hwnd: HWND) {
        let (cfg, tb_cfg, theme, transition, hw_accel, metrics) = {
            let st = self.shared.borrow();
            (
                pill_cfg_from_settings(&st.settings),
                taskbar_cfg_from_settings(&st.settings, st.taskbar_vertical, st.taskbar_dark),
                st.theme,
                st.theme_transition.filter(|tr| tr.is_active()),
                st.settings.hardware_acceleration,
                velt_ui::pill::PillMetrics {
                    cpu_pct: st.cpu_pct,
                    mem_pct: st.mem_pct,
                    mem_used_bytes: st.mem_used_bytes,
                    rx_bps: st.rx_bps,
                    tx_bps: st.tx_bps,
                    gpu_pct: st.gpu_pct,
                    npu_pct: st.npu_pct,
                    disk_pct: st.disk_pct,
                    temp_celsius: st.temp_celsius,
                    #[cfg(feature = "plus")]
                    power_watts: st.power_watts,
                    #[cfg(feature = "plus")]
                    fan_rpm: st.fan_rpm,
                    #[cfg(feature = "plus")]
                    fan_percent: st.fan_percent,
                    cpu_spark: st.cpu_spark,
                },
            )
        };
        let scale = window_scale(hwnd);
        if self.role == PillRole::Floating {
            let (lw, lh) = pill_dimensions_for_theme(
                &theme,
                &cfg,
                metrics.gpu_pct.is_some(),
                metrics.disk_pct.is_some(),
            );
            let pw = (lw * scale).round() as i32;
            let ph = (lh * scale).round() as i32;
            let radius_px = pill_radius_px(&cfg, &theme, ph, scale);
            if (pw, ph, radius_px) != self.last_dims {
                self.last_dims = (pw, ph, radius_px);
                resize_pill_window(hwnd, pw, ph);
                apply_pill_region(hwnd, pw, ph, radius_px);
            }
        }
        if let Some(view) = &mut self.view {
            view.set_dpi((scale * 96.0).round() as u32);
            view.set_render_preference(if hw_accel {
                RenderPreference::Auto
            } else {
                RenderPreference::Software
            });
            view.theme = theme;
            view.transition = transition;
            match self.role {
                PillRole::Floating => view.paint(hwnd, &cfg, metrics),
                PillRole::Taskbar => view.paint_taskbar(hwnd, &tb_cfg, metrics),
            }
        }
    }

    fn on_pill_dpi_changed(&mut self, _hwnd: HWND, dpi: u32) {
        if let Some(view) = &mut self.view {
            view.set_dpi(dpi);
        }
    }

    fn on_pill_size(&mut self, _hwnd: HWND, width: u32, height: u32) {
        if let Some(view) = &mut self.view {
            view.resize(width, height);
        }
    }

    fn on_pill_double_click(&mut self) {
        if self.role != PillRole::Floating {
            return;
        }
        let (action, main_hwnd) = {
            let st = self.shared.borrow();
            (st.settings.floating_pill_dblclick, st.main_hwnd)
        };
        match action {
            velt_core::PillDoubleClickAction::OpenMain => {
                if let Some(main_hwnd) = main_hwnd {
                    toggle_main_window_visibility(main_hwnd);
                }
            }
            velt_core::PillDoubleClickAction::CleanMemory => {
                spawn_pill_clean(&self.shared, CleanTrigger::Pill);
            }
            velt_core::PillDoubleClickAction::CycleStyle => {
                {
                    let mut st = self.shared.borrow_mut();
                    st.settings.floating_pill_style = (st.settings.floating_pill_style + 1) % 4;
                    st.save_settings();
                }
                sync_floating_pill_layout(&self.shared);
            }
        }
    }

    fn on_pill_moved(&mut self, x: i32, y: i32) {
        if self.role != PillRole::Floating {
            return;
        }
        let mut st = self.shared.borrow_mut();
        st.settings.floating_pill_pos = Some((x, y));
        st.save_settings();
    }

    fn on_pill_workarea_changed(&mut self, _hwnd: HWND) {
        if self.role == PillRole::Taskbar && self.shared.borrow().settings.taskbar_display_enabled {
            let dark = query_system_taskbar_dark_mode();
            if let Some(d) = dark {
                self.shared.borrow_mut().taskbar_dark = d;
            }
            sync_taskbar_display_layout(&self.shared);
        }
    }

    fn on_pill_hover(&mut self, hwnd: HWND, lx: f32, ly: f32) {
        let should_repaint = self.role == PillRole::Taskbar
            || self.shared.borrow().settings.floating_pill_style == 1;
        if let Some(view) = &mut self.view {
            view.hover = Some((lx, ly));
        }
        if should_repaint {
            invalidate(hwnd);
        }
    }

    fn on_pill_mouse_leave(&mut self, hwnd: HWND) {
        let should_repaint = self.role == PillRole::Taskbar
            || self.shared.borrow().settings.floating_pill_style == 1;
        if let Some(view) = &mut self.view {
            view.hover = None;
        }
        if should_repaint {
            invalidate(hwnd);
        }
    }

    fn on_pill_quick_action(&mut self, lx: f32, ly: f32) -> bool {
        if self.role == PillRole::Taskbar {
            if let Some(main_hwnd) = self.shared.borrow().main_hwnd {
                toggle_main_window_visibility(main_hwnd);
            }
            return true;
        }
        let has_clean_btn = matches!(self.shared.borrow().settings.floating_pill_style, 0 | 1 | 3);
        if has_clean_btn
            && self
                .view
                .as_ref()
                .is_some_and(|v| v.hit_test_clean_btn(lx, ly))
        {
            spawn_pill_clean(&self.shared, CleanTrigger::Pill);
            return true;
        }
        false
    }

    fn on_pill_right_click(&mut self, hwnd: HWND) {
        let (theme, cpu, mem, style, opacity, locked, dock_side) = {
            let st = self.shared.borrow();
            (
                st.theme,
                st.cpu_pct,
                st.mem_pct,
                st.settings.floating_pill_style,
                st.settings.floating_pill_opacity,
                st.settings.floating_pill_locked,
                st.settings.taskbar_display_side,
            )
        };
        let t = &velt_core::i18n::strings().tray;
        let entries = match self.role {
            PillRole::Taskbar => vec![
                PopupMenuEntry::Header(format!(
                    "{} · CPU {cpu} · MEM {mem:.0}%",
                    t.taskbar_header_prefix,
                    cpu = cpu_label(cpu),
                    mem = Fixed::new(mem)
                )),
                PopupMenuEntry::Action {
                    id: 20,
                    label: t.open_hide_velt.to_owned(),
                    checked: false,
                    danger: false,
                },
                PopupMenuEntry::Action {
                    id: 1,
                    label: t.clean_memory_quick.to_owned(),
                    checked: false,
                    danger: false,
                },
                PopupMenuEntry::Separator,
                PopupMenuEntry::Action {
                    id: 21,
                    label: t.taskbar_pos_left.to_owned(),
                    checked: dock_side == TaskbarDockSide::Left,
                    danger: false,
                },
                PopupMenuEntry::Action {
                    id: 22,
                    label: t.taskbar_pos_right.to_owned(),
                    checked: dock_side == TaskbarDockSide::Right,
                    danger: false,
                },
                PopupMenuEntry::Separator,
                PopupMenuEntry::Action {
                    id: 23,
                    label: t.close_taskbar_display.to_owned(),
                    checked: false,
                    danger: false,
                },
            ],
            PillRole::Floating => vec![
                PopupMenuEntry::Header(format!(
                    "{} · CPU {cpu} · MEM {mem:.0}%",
                    t.pill_header_prefix,
                    cpu = cpu_label(cpu),
                    mem = Fixed::new(mem)
                )),
                PopupMenuEntry::Action {
                    id: 1,
                    label: t.clean_memory_quick.to_owned(),
                    checked: false,
                    danger: false,
                },
                PopupMenuEntry::Separator,
                PopupMenuEntry::Action {
                    id: 2,
                    label: t.pill_style_compact.to_owned(),
                    checked: style == 0,
                    danger: false,
                },
                PopupMenuEntry::Action {
                    id: 3,
                    label: t.pill_style_two_line.to_owned(),
                    checked: style == 1,
                    danger: false,
                },
                PopupMenuEntry::Action {
                    id: 4,
                    label: t.pill_style_bar.to_owned(),
                    checked: style == 2,
                    danger: false,
                },
                PopupMenuEntry::Separator,
                PopupMenuEntry::Action {
                    id: 5,
                    label: t.pill_opacity_100.to_owned(),
                    checked: opacity == 100,
                    danger: false,
                },
                PopupMenuEntry::Action {
                    id: 6,
                    label: t.pill_opacity_92.to_owned(),
                    checked: opacity == 92,
                    danger: false,
                },
                PopupMenuEntry::Action {
                    id: 7,
                    label: t.pill_opacity_82.to_owned(),
                    checked: opacity == 82,
                    danger: false,
                },
                PopupMenuEntry::Action {
                    id: 8,
                    label: t.pill_opacity_72.to_owned(),
                    checked: opacity == 72,
                    danger: false,
                },
                PopupMenuEntry::Separator,
                PopupMenuEntry::Action {
                    id: 9,
                    label: t.pill_lock_position.to_owned(),
                    checked: locked,
                    danger: false,
                },
                PopupMenuEntry::Action {
                    id: 10,
                    label: t.close_desktop_pill.to_owned(),
                    checked: false,
                    danger: false,
                },
            ],
        };
        let dpi = window_dpi(hwnd);
        let Ok(view) = PopupMenuView::new(dpi, theme, entries, RenderPreference::Auto) else {
            return;
        };
        let lh = view.layout.height;
        let handler = AppPopupMenuHandler { view };
        let Some(cmd) = show_popup_menu(
            hwnd,
            POPUP_MENU_WIDTH,
            lh,
            self.role == PillRole::Taskbar,
            handler,
        ) else {
            return;
        };
        match cmd {
            1 => spawn_pill_clean(
                &self.shared,
                if self.role == PillRole::Taskbar {
                    CleanTrigger::Taskbar
                } else {
                    CleanTrigger::Pill
                },
            ),
            2..=4 => {
                let next_style = (cmd - 2) as u8;
                let (main_hwnd, ph) = {
                    let mut st = self.shared.borrow_mut();
                    st.settings.floating_pill_style = next_style;
                    st.save_settings();
                    (st.main_hwnd, st.pill_hwnd)
                };
                if let Some(p) = ph {
                    invalidate(p);
                }
                if let Some(mh) = main_hwnd {
                    invalidate(mh);
                }
            }
            5..=8 => {
                let next_op = match cmd {
                    5 => 100,
                    6 => 92,
                    7 => 82,
                    _ => 72,
                };
                let (main_hwnd, ph) = {
                    let mut st = self.shared.borrow_mut();
                    st.settings.floating_pill_opacity = next_op;
                    st.save_settings();
                    (st.main_hwnd, st.pill_hwnd)
                };
                if let Some(p) = ph {
                    set_pill_opacity(p, next_op);
                }
                if let Some(mh) = main_hwnd {
                    invalidate(mh);
                }
            }
            9 => {
                let main_hwnd = {
                    let mut st = self.shared.borrow_mut();
                    st.settings.floating_pill_locked = !st.settings.floating_pill_locked;
                    st.save_settings();
                    st.main_hwnd
                };
                if let Some(mh) = main_hwnd {
                    invalidate(mh);
                }
            }
            10 => {
                {
                    let mut st = self.shared.borrow_mut();
                    st.settings.floating_pill_enabled = false;
                    st.save_settings();
                }
                sync_floating_pill_layout(&self.shared);
                if let Some(mh) = self.shared.borrow().main_hwnd {
                    invalidate(mh);
                }
            }
            20 => {
                if let Some(mh) = self.shared.borrow().main_hwnd {
                    toggle_main_window_visibility(mh);
                }
            }
            21 | 22 => {
                let next = if cmd == 21 {
                    TaskbarDockSide::Left
                } else {
                    TaskbarDockSide::Right
                };
                let main_hwnd = {
                    let mut st = self.shared.borrow_mut();
                    st.settings.taskbar_display_side = next;
                    st.save_settings();
                    st.main_hwnd
                };
                sync_taskbar_display_layout(&self.shared);
                if let Some(mh) = main_hwnd {
                    invalidate(mh);
                }
            }
            23 => {
                let (main_hwnd, th) = {
                    let mut st = self.shared.borrow_mut();
                    st.settings.taskbar_display_enabled = false;
                    st.save_settings();
                    (st.main_hwnd, st.taskbar_hwnd)
                };
                if let Some(t) = th {
                    set_pill_visible(t, false);
                }
                if let Some(mh) = main_hwnd {
                    invalidate(mh);
                }
            }
            _ => {}
        }
    }

    fn is_pill_locked(&self) -> bool {
        self.role == PillRole::Taskbar || self.shared.borrow().settings.floating_pill_locked
    }

    fn pill_snap_edge(&self) -> bool {
        self.role == PillRole::Floating && self.shared.borrow().settings.floating_pill_snap_edge
    }
}
