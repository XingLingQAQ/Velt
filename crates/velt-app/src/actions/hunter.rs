use velt_state::ViewMode;
use velt_ui::{ActiveTab, FocusedInput, HunterMode, UiAction};
use windows::Win32::Foundation::HWND;

use super::DispatchFlow;
use crate::{VeltApp, pick_files_dialog, pick_folder_dialog};

pub(crate) fn handle(app: &mut VeltApp, hwnd: HWND, action: &UiAction) -> Option<DispatchFlow> {
    match action {
        UiAction::SetHunterMode(mode) => {
            if let Some(ui) = &mut app.ui {
                if ui.hunter_mode != *mode {
                    ui.trigger_tab_fade();
                }
                ui.hunter_mode = *mode;
                ui.clear_text_focus();
                ui.reset_scroll();
            }
        }
        UiAction::FocusHunterInput => {
            if let Some(ui) = &mut app.ui {
                let target = match ui.hunter_mode {
                    HunterMode::File => FocusedInput::HunterFile,
                    HunterMode::Port => FocusedInput::HunterPort,
                };
                ui.set_focused_input(target);
            }
        }
        UiAction::RunHunterFileCheck => {
            let path = app
                .ui
                .as_ref()
                .map(|u| u.hunter_file_input.clone())
                .unwrap_or_default();
            if path.trim().is_empty() {
                if let Some(ui) = &mut app.ui {
                    ui.show_toast("请输入或拖入文件/目录路径");
                }
            } else {
                app.inspect_file_locks(&path);
            }
        }
        UiAction::ClearHunterFile => {
            if let Some(worker) = &app.locker_worker {
                worker.cancel();
            }
            if let Some(ui) = &mut app.ui {
                ui.hunter_file_input.clear();
                ui.hunter_queried_path = None;
                ui.hunter_selected_summary = None;
                ui.hunter_lockers.clear();
                ui.hunter_error = None;
                ui.text_selected_all = false;
                ui.reset_scroll();
            }
        }
        UiAction::PickHunterFiles => {
            let files = pick_files_dialog(hwnd);
            if !files.is_empty() {
                app.inspect_lock_paths(&files);
            }
        }
        UiAction::PickHunterFolder => {
            if let Some(folder) = pick_folder_dialog(hwnd) {
                app.inspect_lock_paths(&[folder]);
            }
        }
        UiAction::RunHunterPortQuery => {
            if let Some(ui) = &mut app.ui {
                ui.clear_text_focus();
                ui.reset_scroll();
                let cnt = ui.hunter_filtered_ports(&app.state).len();
                ui.show_toast(super::fmt_u64("匹配到 ", cnt as u64, " 个端口"));
            }
        }
        UiAction::SelectQuickPort(port) => {
            if let Some(ui) = &mut app.ui {
                ui.hunter_mode = HunterMode::Port;
                ui.hunter_port_input = super::fmt_u64(":", *port as u64, "");
                ui.clear_text_focus();
                ui.reset_scroll();
            }
        }
        UiAction::ClearHunterPort => {
            if let Some(ui) = &mut app.ui {
                ui.hunter_port_input.clear();
                ui.text_selected_all = false;
                ui.reset_scroll();
            }
        }
        UiAction::SetPortProtoFilter(filter) => {
            if let Some(ui) = &mut app.ui {
                ui.set_port_proto_filter(*filter);
            }
        }
        UiAction::SetPortStateFilter(filter) => {
            if let Some(ui) = &mut app.ui {
                ui.set_port_state_filter(*filter);
            }
        }
        UiAction::TogglePortGroupByApp => {
            if let Some(ui) = &mut app.ui {
                ui.toggle_port_group_by_app();
            }
        }
        UiAction::TogglePortGroup(key) => {
            if let Some(ui) = &mut app.ui {
                ui.toggle_port_group(key);
            }
        }
        UiAction::CopyHunterPortAddress(key) => {
            let target = app
                .state
                .latest
                .as_ref()
                .and_then(|s| s.ports.iter().find(|p| key.matches(p)))
                .map(|p| format!("{}:{}", p.local_addr, p.local_port));
            match target {
                Some(addr) => {
                    let ok = app.write_input_clipboard(hwnd, &addr);
                    if let Some(ui) = &mut app.ui {
                        ui.show_toast(if ok {
                            super::concat_str("已复制端口地址 ", &addr, "")
                        } else {
                            "复制失败".to_owned()
                        });
                    }
                }
                None => {
                    if let Some(ui) = &mut app.ui {
                        ui.show_toast("未找到目标端口条目（列表已更新）");
                    }
                }
            }
        }
        UiAction::LocatePortPid(pid, created) => {
            if !app.state.is_process_live((*pid, *created)) {
                if let Some(ui) = &mut app.ui {
                    ui.show_toast("目标实例已退出，请刷新端口列表");
                }
                return Some(DispatchFlow::Continue);
            }
            app.state.mode = ViewMode::Pro;
            if !app.state.reveal_process(*pid) {
                if let Some(ui) = &mut app.ui {
                    ui.show_toast("目标进程当前不可见");
                }
                return Some(DispatchFlow::Continue);
            }
            if let Some(ui) = &mut app.ui {
                ui.drawer_open = true;
                ui.set_active_tab(ActiveTab::Processes);
                ui.scroll_to_pid(&app.state, *pid);
                ui.show_toast(super::fmt_u64("已定位 PID ", *pid as u64, ""));
            }
            app.refresh_selected_detail();
        }
        UiAction::KillPortPid(key, created) => {
            super::process::request_end(app, key.pid, *created, false, Some(key.clone()));
        }
        UiAction::DisconnectHunterTcp(_) => {
            // A listener lacks the remote endpoint and a stable connection
            // identity. Never interpret it as approval to drop all sessions.
            if let Some(ui) = &mut app.ui {
                ui.show_toast("监听端口无法唯一标识 TCP 会话，未断开任何连接");
            }
        }
        UiAction::CopyHunterPortName(key) => {
            let name = app
                .state
                .latest
                .as_ref()
                .and_then(|s| s.ports.iter().find(|p| key.matches(p)))
                .map(|p| {
                    if p.process_name.is_empty() {
                        format!("{}:{}", p.local_addr, p.local_port)
                    } else {
                        p.process_name.clone()
                    }
                });
            match name {
                Some(name) => {
                    let ok = app.write_input_clipboard(hwnd, &name);
                    if let Some(ui) = &mut app.ui {
                        ui.show_toast(if ok {
                            super::concat_str("已复制名称 ", &name, "")
                        } else {
                            "复制失败".to_owned()
                        });
                    }
                }
                None => {
                    if let Some(ui) = &mut app.ui {
                        ui.show_toast("未找到目标端口条目（列表已更新）");
                    }
                }
            }
        }
        UiAction::CopyHunterPortRow(key) => {
            let detail = app
                .state
                .latest
                .as_ref()
                .and_then(|s| s.ports.iter().find(|p| key.matches(p)))
                .map(velt_state::format_port_row_detail);
            match detail {
                Some(text) => {
                    let ok = app.write_input_clipboard(hwnd, &text);
                    if let Some(ui) = &mut app.ui {
                        ui.show_toast(if ok {
                            "已复制端口整行详情"
                        } else {
                            "复制失败"
                        });
                    }
                }
                None => {
                    if let Some(ui) = &mut app.ui {
                        ui.show_toast("未找到目标端口条目（列表已更新）");
                    }
                }
            }
        }
        UiAction::FlushDnsCache => {
            app.run_flush_dns();
        }
        _ => return None,
    }
    Some(DispatchFlow::Continue)
}
