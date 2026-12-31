//! Application action handlers for tab/modal navigation, palette commands, and theme switching.
use super::DispatchFlow;
use crate::VeltApp;
#[cfg(feature = "plus")]
use velt_core::CoreError;
#[cfg(feature = "plus")]
use velt_core::plus::{
    ElevatedIdentity, PlusClient, PlusRequest, PlusResponse, launch_as_identity,
};
use velt_core::{explorer_pids, restart_explorer, run_new_task};
use velt_state::{SortColumn, ViewMode};
#[cfg(feature = "plus")]
use velt_ui::RunIdentityMode;
use velt_ui::{ActiveTab, FocusedInput, UiAction};
#[cfg(feature = "plus")]
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::Foundation::HWND;

pub(crate) fn open_pro_inspector(app: &mut VeltApp, pid: u32) {
    if !app.state.reveal_process(pid) {
        app.state.select_process(pid);
    }
    if let Some(ui) = &mut app.ui {
        ui.drawer_open = true;
        ui.set_active_tab(ActiveTab::Processes);
        ui.scroll_to_pid(&app.state, pid);
        ui.reset_drawer_scroll();
    }
    app.refresh_selected_detail();
}

pub(crate) fn confirm_restart_explorer(app: &mut VeltApp) {
    if let Some(ui) = &mut app.ui {
        ui.restart_explorer_modal_open = false;
    }
    let pids = app
        .state
        .latest
        .as_ref()
        .map(|s| explorer_pids(&s.processes))
        .unwrap_or_default();
    app.run_task(move || {
        let i18n = velt_core::i18n::strings();
        match restart_explorer(&pids) {
            Ok(()) => i18n.app.explorer_restarted.to_owned(),
            Err(e) => super::fmt_err(i18n.errors.restart_explorer_failed, &e),
        }
    });
}

#[cfg(feature = "plus")]
fn split_command_exe_and_args(raw: &str) -> (String, String) {
    let s = raw.trim();
    if let Some(rest) = s.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            let exe = rest[..end].trim().to_owned();
            let args = rest[end + 1..].trim().to_owned();
            return (exe, args);
        }
        return (rest.trim().to_owned(), String::new());
    }
    match s.split_once(char::is_whitespace) {
        Some((exe, args)) => (exe.to_owned(), args.trim().to_owned()),
        None => (s.to_owned(), String::new()),
    }
}

#[cfg(not(feature = "plus"))]
pub(crate) fn submit_run_modal(app: &mut VeltApp) {
    let (cmd, admin) = app
        .ui
        .as_ref()
        .map(|u| (u.run_input.clone(), u.run_as_admin))
        .unwrap_or_default();
    if let Some(ui) = &mut app.ui {
        ui.run_modal_open = false;
        ui.clear_text_focus();
    }
    if !cmd.trim().is_empty() {
        let launched = app.launched_command.clone();
        app.run_task(move || {
            let i18n = velt_core::i18n::strings();
            match run_new_task(&cmd, admin) {
                Ok(()) => {
                    if let Ok(mut slot) = launched.lock() {
                        *slot = Some(cmd.clone());
                    }
                    super::concat_str(i18n.app.task_launched_prefix, cmd.trim(), "")
                }
                Err(e) => super::fmt_err(i18n.errors.launch_failed, &e),
            }
        });
    }
}

#[cfg(feature = "plus")]
pub(crate) fn submit_run_modal(app: &mut VeltApp) {
    let (cmd, admin, identity) = app
        .ui
        .as_ref()
        .map(|u| (u.run_input.clone(), u.run_as_admin, u.run_identity))
        .unwrap_or_default();
    if let Some(ui) = &mut app.ui {
        ui.run_modal_open = false;
        ui.clear_text_focus();
    }
    if !cmd.trim().is_empty() {
        let launched = app.launched_command.clone();
        match identity {
            RunIdentityMode::System | RunIdentityMode::TrustedInstaller => {
                let target_id = if identity == RunIdentityMode::System {
                    ElevatedIdentity::System
                } else {
                    ElevatedIdentity::TrustedInstaller
                };
                let id_label = if identity == RunIdentityMode::System {
                    "SYSTEM"
                } else {
                    "TrustedInstaller"
                };
                let (exe_path, args) = split_command_exe_and_args(&cmd);
                app.run_task(move || {
                    let i18n = velt_core::i18n::strings();
                    if exe_path.is_empty() {
                        return i18n.errors.launch_failed.to_owned();
                    }
                    let client = PlusClient::new();
                    let req = PlusRequest::LaunchElevated {
                        identity: target_id,
                        exe_path: exe_path.clone(),
                        args: args.clone(),
                    };
                    let res = match client.request(&req) {
                        Ok(PlusResponse::Launched { pid }) => Ok(pid),
                        Ok(PlusResponse::Error { message, .. }) => Err(message),
                        Ok(_) => Err("Unexpected response from VeltService".to_owned()),
                        Err(CoreError::Win32(code)) if code == ERROR_FILE_NOT_FOUND.0 => {
                            launch_as_identity(target_id, &exe_path, &args, None).map_err(|e| {
                                format!("{e} (install/start VeltService for {id_label} launch)")
                            })
                        }
                        Err(e) => Err(format!("VeltService launch error: {e}")),
                    };
                    match res {
                        Ok(pid) => {
                            if let Ok(mut slot) = launched.lock() {
                                *slot = Some(cmd.clone());
                            }
                            format!(
                                "{}{} ({id_label}, PID {pid})",
                                i18n.app.task_launched_prefix,
                                cmd.trim()
                            )
                        }
                        Err(msg) => format!("{}: {msg}", i18n.errors.launch_failed),
                    }
                });
            }
            RunIdentityMode::Standard | RunIdentityMode::Admin => {
                app.run_task(move || {
                    let i18n = velt_core::i18n::strings();
                    match run_new_task(&cmd, admin) {
                        Ok(()) => {
                            if let Ok(mut slot) = launched.lock() {
                                *slot = Some(cmd.clone());
                            }
                            super::concat_str(i18n.app.task_launched_prefix, cmd.trim(), "")
                        }
                        Err(e) => super::fmt_err(i18n.errors.launch_failed, &e),
                    }
                });
            }
        }
    }
}

pub(super) fn sync_process_columns(app: &mut VeltApp) {
    let st = app.pill_shared.borrow();
    let settings = &st.settings;
    if let Some(ui) = &mut app.ui {
        ui.apply_process_columns(settings);
    }
    // A hidden sort key would either silently keep ordering the list (Paper)
    // or force the column back into view (Fluent and Neutral).
    let visible = match app.state.sort {
        SortColumn::Status => settings.proc_col_status,
        SortColumn::Gpu => settings.proc_col_gpu,
        SortColumn::Disk => settings.proc_col_disk,
        SortColumn::Net => settings.proc_col_net,
        SortColumn::Threads => settings.proc_col_threads,
        _ => true,
    };
    if !visible {
        app.state.toggle_sort(SortColumn::Memory);
    }
}

pub(crate) fn handle(app: &mut VeltApp, hwnd: HWND, action: &UiAction) -> Option<DispatchFlow> {
    match action {
        UiAction::SelectTab(tab) => app.select_tab(*tab),
        UiAction::TogglePerfCompact => {
            if let Some(ui) = &mut app.ui {
                ui.set_perf_compact(!ui.perf_compact());
            }
        }
        UiAction::OpenDayHistory(metric) => {
            if let Some(ui) = &mut app.ui {
                ui.active_metric = velt_ui::PerfMetric::History;
                ui.history_view_mode = velt_ui::HistoryViewMode::System;
                ui.history_metric = *metric;
                ui.history_window_7d = false;
                ui.set_history_zoom(None);
                ui.reset_scroll();
            }
            app.sync_history_subscription();
        }
        UiAction::SelectMetric(metric) => {
            if let Some(ui) = &mut app.ui {
                ui.active_metric = *metric;
                ui.reset_scroll();
            }
            app.sync_history_subscription();
        }
        UiAction::SelectHeroMetric(idx) => {
            if let Some(ui) = &mut app.ui {
                ui.select_hero_metric(*idx);
            }
            let target_col = match *idx {
                0 => SortColumn::Cpu,
                1 => SortColumn::Memory,
                2 => SortColumn::Gpu,
                3 => SortColumn::Disk,
                _ => SortColumn::Net,
            };
            if app.state.sort != target_col || app.state.sort_asc {
                app.state.sort = target_col;
                app.state.sort_asc = false;
                app.state.view_rev = app.state.view_rev.wrapping_add(1);
            }
        }
        UiAction::JumpPerfMetric(metric) => {
            app.select_tab(ActiveTab::Performance);
            if let Some(ui) = &mut app.ui {
                ui.set_perf_compact(false);
                ui.active_metric = *metric;
                ui.reset_scroll();
            }
            app.sync_history_subscription();
        }
        UiAction::SetMode(mode) => {
            app.state.mode = *mode;
            if let Some(ui) = &mut app.ui {
                if ui.uses_left_nav() {
                    ui.col_menu_open = false;
                } else {
                    ui.drawer_open = *mode == ViewMode::Pro;
                }
            }
            app.clear_selection_if_hidden();
            app.refresh_selected_detail();
        }
        UiAction::SetFilter(filter) => {
            app.state.filter = *filter;
            app.state.leak_filter_only = false;
            if let Some(ui) = &mut app.ui {
                ui.reset_scroll();
            }
            app.clear_selection_if_hidden();
        }
        UiAction::ToggleTreeView => {
            app.state.tree_view = !app.state.tree_view;
            if let Some(ui) = &mut app.ui {
                ui.reset_scroll();
            }
        }
        UiAction::ToggleCategory(category) => {
            if let Some(ui) = &mut app.ui {
                ui.trigger_proc_cat_expand(*category as u8);
            }
            app.state.toggle_category_collapsed(*category);
            app.clear_selection_if_hidden();
            app.ensure_animating(hwnd);
        }
        UiAction::ToggleCpuGrid => {
            if let Some(ui) = &mut app.ui {
                ui.cpu_grid_mode = !ui.cpu_grid_mode;
                ui.reset_scroll();
            }
        }
        UiAction::SetCpuGrid(grid) => {
            if let Some(ui) = &mut app.ui {
                if ui.cpu_grid_mode != *grid {
                    ui.trigger_tab_fade();
                }
                ui.cpu_grid_mode = *grid;
                ui.reset_scroll();
            }
        }
        UiAction::SelectCpuCore(core) => {
            if let Some(ui) = &mut app.ui {
                ui.selected_cpu_core = *core;
            }
        }
        UiAction::DismissAnomalyBanner => {
            if let Some(ui) = &mut app.ui {
                ui.anomaly_banner_dismissed_count = app.state.leak_alerts().len();
            }
        }
        UiAction::ToggleExpandSession(session_id) => {
            if app
                .ui
                .as_mut()
                .is_some_and(|ui| ui.toggle_expand_user_session(*session_id))
            {
                app.ensure_animating(hwnd);
            }
        }
        UiAction::ToggleExpandUserGroup(session_id, group_key) => {
            if app
                .ui
                .as_mut()
                .is_some_and(|ui| ui.toggle_expand_user_group(*session_id, group_key.clone()))
            {
                app.ensure_animating(hwnd);
            }
        }
        UiAction::ZoomHistoryIn => {
            if let Some(ui) = &mut app.ui {
                let cx = ui.history_plot.x + ui.history_plot.w * 0.5;
                ui.zoom_history_at(cx, 1.0);
            }
        }
        UiAction::ZoomHistoryOut => {
            if let Some(ui) = &mut app.ui {
                let cx = ui.history_plot.x + ui.history_plot.w * 0.5;
                ui.zoom_history_at(cx, -1.0);
            }
        }
        UiAction::CycleSort => {
            let next = match app.state.sort {
                SortColumn::Memory => SortColumn::Cpu,
                SortColumn::Cpu => SortColumn::Name,
                _ => SortColumn::Memory,
            };
            app.state.sort = next;
            app.state.sort_asc = next.default_asc();
            app.state.view_rev = app.state.view_rev.wrapping_add(1);
        }
        UiAction::SortBy(col) => {
            app.state.toggle_sort(*col);
            let hero_idx = match *col {
                SortColumn::Cpu => Some(0),
                SortColumn::Memory => Some(1),
                SortColumn::Gpu => Some(2),
                SortColumn::Disk => Some(3),
                SortColumn::Net => Some(4),
                _ => None,
            };
            if let (Some(idx), Some(ui)) = (hero_idx, &mut app.ui) {
                ui.select_hero_metric(idx);
            }
        }
        UiAction::TogglePause => {
            app.state.set_paused(!app.state.paused);
        }
        UiAction::CloseDrawer => {
            if let Some(ui) = &mut app.ui {
                ui.drawer_open = false;
                ui.selected_working_directory = None;
            }
            app.detail_request = None;
        }
        UiAction::ToggleDrawer => {
            let opened = if let Some(ui) = &mut app.ui {
                ui.drawer_open = !ui.drawer_open;
                if !ui.drawer_open {
                    ui.selected_working_directory = None;
                }
                ui.drawer_open
            } else {
                false
            };
            if opened {
                app.refresh_selected_detail();
            } else {
                app.detail_request = None;
            }
        }
        UiAction::JumpSettingsSection(idx) => {
            if let Some(ui) = &mut app.ui {
                ui.set_settings_category(*idx);
            }
        }
        UiAction::InspectInstance(pid, created) => {
            if app.state.is_process_live((*pid, *created)) {
                open_pro_inspector(app, *pid);
            }
        }
        UiAction::OpenProcessMenu(pid, created) => {
            if app.state.is_process_live((*pid, *created))
                && app
                    .ui
                    .as_mut()
                    .is_some_and(|ui| ui.open_process_menu(*pid, *created))
            {
                app.state.select_process_instance(*pid, *created);
                app.refresh_selected_detail();
                app.ensure_animating(hwnd);
            }
        }
        UiAction::OpenProInspectorPid(pid) => open_pro_inspector(app, *pid),
        UiAction::CloseWaitChainModal => {
            if let Some(worker) = &app.wait_worker {
                worker.cancel();
            }
            if let Some(ui) = &mut app.ui {
                ui.wait_chain_modal = None;
            }
        }
        UiAction::SelectNetAdapter(luid) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.selected_net_adapter_luid = *luid;
                st.save_settings();
            }
            let s = &velt_core::i18n::strings().app;
            let label = if let Some(target) = *luid {
                app.state
                    .latest
                    .as_ref()
                    .and_then(|s| s.summary.net_adapters.iter().find(|a| a.luid == target))
                    .map(|a| a.name.clone())
                    .unwrap_or_else(|| s.selected_adapter_fallback.to_owned())
            } else {
                s.all_active_adapters.to_owned()
            };
            app.state.select_net_adapter(*luid);
            if let Some(collector) = &app.collector {
                collector.set_net_adapter(*luid);
            }
            if let Some(ui) = &mut app.ui {
                ui.show_toast(super::concat_str(s.net_monitor_switched_prefix, &label, ""));
            }
            app.ensure_animating(hwnd);
        }
        UiAction::SelectGpu(luid) => {
            app.state.select_gpu(*luid);
            app.ensure_animating(hwnd);
        }
        UiAction::SelectNpu(luid) => {
            app.state.select_npu(*luid);
            app.ensure_animating(hwnd);
        }
        UiAction::SelectDisk(disk_idx) => {
            let instance = disk_idx.and_then(|idx| {
                app.state
                    .latest
                    .as_ref()
                    .and_then(|s| s.summary.disks.get(idx))
                    .map(|d| d.instance.clone())
            });
            app.state.select_disk(instance);
            if let Some(ui) = &mut app.ui {
                ui.list_scroll.offset = 0.0;
                if ui.disk_smart_view {
                    app.request_disk_smart();
                } else {
                    app.invalidate_disk_smart_request();
                }
            }
            app.ensure_animating(hwnd);
        }
        UiAction::SetDiskViewSmart(is_smart) => {
            let need_query = if let Some(ui) = &mut app.ui {
                ui.disk_smart_view = *is_smart;
                ui.list_scroll.offset = 0.0;
                *is_smart && ui.disk_smart_health.is_empty()
            } else {
                false
            };
            if need_query {
                app.request_disk_smart();
            } else if !*is_smart {
                app.invalidate_disk_smart_request();
            }
            app.ensure_animating(hwnd);
        }
        UiAction::RefreshDiskSmart => {
            app.request_disk_smart();
            app.ensure_animating(hwnd);
        }
        UiAction::ToggleColMenu => {
            if let Some(ui) = &mut app.ui {
                ui.col_menu_open = !ui.col_menu_open;
            }
        }
        UiAction::ToggleProcCol(idx) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                let col = match *idx {
                    0 => &mut st.settings.proc_col_status,
                    1 => &mut st.settings.proc_col_gpu,
                    2 => &mut st.settings.proc_col_disk,
                    3 => &mut st.settings.proc_col_net,
                    4 => &mut st.settings.proc_col_threads,
                    _ => return Some(DispatchFlow::Continue),
                };
                *col = !*col;
                st.save_settings();
            }
            sync_process_columns(app);
        }
        UiAction::OpenRunModal => {
            if let Some(ui) = &mut app.ui {
                ui.col_menu_open = false;
                ui.run_modal_open = true;
                #[cfg(feature = "plus")]
                {
                    ui.run_identity = if ui.run_as_admin {
                        RunIdentityMode::Admin
                    } else {
                        RunIdentityMode::Standard
                    };
                }
                ui.set_focused_input(FocusedInput::RunInput);
            }
        }
        UiAction::RequestRestartExplorer => {
            if let Some(ui) = &mut app.ui {
                ui.col_menu_open = false;
                ui.open_restart_explorer_confirm();
            }
        }
        UiAction::CancelRestartExplorer => {
            if let Some(ui) = &mut app.ui {
                ui.restart_explorer_modal_open = false;
            }
        }
        UiAction::ConfirmRestartExplorer => confirm_restart_explorer(app),
        UiAction::ExportCsv(tab) => {
            let default_name = match tab {
                ActiveTab::Processes => "velt-processes.csv",
                ActiveTab::Services => "velt-services.csv",
                ActiveTab::Startup => "velt-startup.csv",
                ActiveTab::Hunter => "velt-ports.csv",
                #[cfg(feature = "plus")]
                ActiveTab::Kernel => "velt-kernel.csv",
                _ => "velt-export.csv",
            };
            if let Some(ui) = &mut app.ui {
                ui.col_menu_open = false;
            }
            #[cfg(test)]
            let destination = if app.input_probe.is_some() {
                Some(String::new())
            } else {
                crate::pick_save_csv_dialog(hwnd, default_name)
            };
            #[cfg(not(test))]
            let destination = crate::pick_save_csv_dialog(hwnd, default_name);
            if let Some(path) = destination {
                let csv_data = match tab {
                    ActiveTab::Processes => {
                        let cols = app.ui.as_ref().map_or(
                            velt_state::ProcessCsvColumns {
                                show_pid: true,
                                show_status: true,
                                show_gpu: false,
                                show_disk: true,
                                show_net: true,
                                show_threads: false,
                            },
                            |u| velt_state::ProcessCsvColumns {
                                show_pid: true,
                                show_status: u.show_col_status,
                                show_gpu: u.show_col_gpu,
                                show_disk: u.show_col_disk,
                                show_net: u.show_col_net,
                                show_threads: u.show_col_threads,
                            },
                        );
                        app.state.process_csv(cols)
                    }
                    ActiveTab::Services => {
                        let list: Vec<&velt_core::ServiceInfo> = app
                            .ui
                            .as_ref()
                            .map(|u| {
                                u.services
                                    .iter()
                                    .filter(|s| {
                                        velt_state::service_matches_query(
                                            s,
                                            &app.state.search_query,
                                        )
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        velt_state::export_services_csv(&list)
                    }
                    ActiveTab::Startup => {
                        let empty = Vec::new();
                        let startups = app.ui.as_ref().map_or(&empty, |u| &u.startups);
                        velt_state::export_startup_csv(startups)
                    }
                    ActiveTab::Hunter => {
                        let ports = app
                            .ui
                            .as_ref()
                            .map(|u| u.hunter_filtered_ports(&app.state))
                            .unwrap_or_default();
                        velt_state::export_ports_csv(&ports)
                    }
                    #[cfg(feature = "plus")]
                    ActiveTab::Kernel => {
                        use std::fmt::Write as _;
                        let mut out = String::from(
                            "unix_secs,top_dpc_driver,top_dpc_us,top_isr_driver,top_isr_us,cswitch_k_per_sec\n",
                        );
                        if let Some(ui) = &app.ui {
                            for s in &ui.plus.kernel_samples {
                                let _ = writeln!(
                                    out,
                                    "{},{},{},{},{},{:.2}",
                                    s.unix_secs,
                                    s.top_dpc_driver,
                                    s.top_dpc_us,
                                    s.top_isr_driver,
                                    s.top_isr_us,
                                    s.cswitch_k_per_sec,
                                );
                            }
                        }
                        out
                    }
                    _ => String::new(),
                };
                #[cfg(test)]
                if let Some(probe) = &mut app.input_probe {
                    probe.csv = Some(csv_data);
                    return Some(DispatchFlow::Continue);
                }
                let s = velt_core::i18n::strings();
                let msg = match std::fs::write(&path, csv_data.as_bytes()) {
                    Ok(()) => super::concat_str(s.app.csv_exported_prefix, &path, ""),
                    Err(e) => super::fmt_err(s.errors.export_csv_failed, &e),
                };
                if let Some(ui) = &mut app.ui {
                    ui.show_toast(msg);
                }
            }
        }
        UiAction::CloseRunModal => {
            if let Some(ui) = &mut app.ui {
                ui.run_modal_open = false;
                ui.clear_text_focus();
            }
        }
        UiAction::ToggleRunAsAdmin => {
            if let Some(ui) = &mut app.ui {
                ui.run_as_admin = !ui.run_as_admin;
                #[cfg(feature = "plus")]
                {
                    ui.run_identity = if ui.run_as_admin {
                        RunIdentityMode::Admin
                    } else {
                        RunIdentityMode::Standard
                    };
                }
            }
        }
        #[cfg(feature = "plus")]
        UiAction::SetRunIdentity(mode) => {
            if let Some(ui) = &mut app.ui {
                ui.run_identity = *mode;
                ui.run_as_admin = matches!(mode, RunIdentityMode::Admin);
            }
        }
        UiAction::SubmitRunModal => submit_run_modal(app),
        UiAction::FocusSearch
        | UiAction::FocusRunInput
        | UiAction::FocusRuleInput
        | UiAction::FocusRuleMemory => {}
        UiAction::ClearSearch => {
            app.state.search_query.clear();
            app.clear_selection_if_hidden();
            if let Some(ui) = &mut app.ui {
                ui.set_focused_input(FocusedInput::Search);
                ui.reset_scroll();
            }
        }
        UiAction::ToggleMessageDetails => {
            if let Some(ui) = &mut app.ui {
                ui.toggle_message_details();
            }
        }
        UiAction::CopyMessageDetails => {
            if let Some(text) = app
                .ui
                .as_ref()
                .and_then(|ui| ui.visible_message())
                .map(str::to_owned)
            {
                let copied = app.write_input_clipboard(hwnd, &text);
                if let Some(ui) = &mut app.ui {
                    ui.set_message_copy_result(copied);
                }
            }
        }
        UiAction::DismissErrorToast => {
            if let Some(ui) = &mut app.ui {
                ui.dismiss_error_toast();
            }
        }
        UiAction::OpenPalette => {
            if let Some(ui) = &mut app.ui {
                ui.palette_open = true;
                ui.palette_input.clear();
                ui.palette_selected = 0;
                ui.reset_palette_input_state();
            }
        }
        UiAction::ClosePalette => {
            if let Some(ui) = &mut app.ui {
                ui.palette_open = false;
                ui.reset_palette_input_state();
            }
        }
        UiAction::ClearPaletteInput => {
            if let Some(ui) = &mut app.ui {
                ui.palette_input.clear();
                ui.palette_selected = 0;
                ui.reset_palette_input_state();
            }
        }
        UiAction::ExecutePaletteIdx(idx) => app.fill_palette_suggestion(*idx),
        _ => return None,
    }
    Some(DispatchFlow::Continue)
}
